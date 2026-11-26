use std::collections::BTreeMap;
use std::fmt::Write as _;

use leptoskit_auth::Account;
use leptoskit_db::Connection;
use leptoskit_db::Db;
use leptoskit_db::DbError;
use leptoskit_db::DecodeError;
use leptoskit_db::Id;
use leptoskit_db::Read;
use leptoskit_db::Shape;
use leptoskit_db::Statement;
use leptoskit_db::Tx;
use leptoskit_db::Value;
use leptoskit_db::now;
use plumb_shared::case::PlaybackStep;
use plumb_shared::narration::narration_text_hash;

use super::Case;
use super::CaseWalkthroughAudio;
use super::NarrationConfirmation;
use super::NarrationLease;
use super::NarrationUsage;
use super::NewCaseWalkthroughAudio;
use super::WalkthroughAudio;

const NARRATION_WRITE: &str = "reserve or store owner-requested walkthrough speech";
const CONFIRMATION_SECONDS: i64 = 900;
const RETRY_SECONDS: i64 = 3600;
const ORPHAN_SECONDS: i64 = 7 * 24 * 60 * 60;

/// Provider request metadata retained with the audio.
pub struct NarrationClipSpec<'a> {
	/// Address of the full synthesis request.
	pub hash: &'a str,
	/// Exact case playback text associated with the request.
	pub text_hash: &'a str,
	/// Number of characters that will be sent.
	pub characters: i64,
	/// Provider ID of the stock voice.
	pub voice_id: &'a str,
	/// Provider model.
	pub model: &'a str,
	/// Provider output encoding.
	pub output_format: &'a str,
}

/// UTC daily character budgets.
#[derive(Clone, Copy)]
pub struct NarrationBudgets {
	/// Limit for an individual account.
	pub account: i64,
	/// Limit for the whole database, including all server processes using it.
	pub server: i64,
	/// Maximum bytes stored across all accounts.
	pub storage: i64,
	/// Space reserved before each provider call.
	pub max_clip_bytes: i64,
}

/// A job's exclusive reservation of a set of clips.
pub struct NarrationReservation {
	token: String,
	owner: Id<Account>,
	/// Clips to synthesize, in the same order as the request specifications.
	pub clips_to_generate: Vec<Option<Id<WalkthroughAudio>>>,
}

/// Why no further synthesis can take place.
#[derive(Debug, thiserror::Error)]
pub enum NarrationStoreError {
	/// An account may run one job at a time.
	#[error("this account already has a narration job running")]
	AccountBusy,
	/// An approval is missing, used, expired, or no longer matches the preview.
	#[error("preview the current walkthrough narration before confirming it")]
	ConfirmationRequired,
	/// There is too little space for one provider response.
	#[error("the walkthrough audio store is full ({0} byte limit)")]
	StorageFull(i64),
	/// The account has reached its daily cap.
	#[error("this narration would exceed the account's daily character limit ({0})")]
	AccountBudget(i64),
	/// The deployment has reached its daily cap.
	#[error("this narration would exceed the server's daily character limit ({0})")]
	ServerBudget(i64),
	/// The job's temporary claim no longer holds.
	#[error("the narration job expired")]
	Expired,
	/// The database failed an operation.
	#[error(transparent)]
	Database(#[from] DbError),
}

#[derive(Shape)]
#[db(from = WalkthroughAudio)]
struct ClipAddress {
	id: Id<WalkthroughAudio>,
	audio_hash: Option<String>,
}

#[derive(Shape)]
#[db(from = WalkthroughAudio)]
struct ClipClaim {
	id: Id<WalkthroughAudio>,
	hash: String,
	audio_hash: Option<String>,
	expires_at: Option<i64>,
	retry_at: Option<i64>,
}

/// Completed clip addresses attached to the requested case and texts.
///
/// The caller has to verify case visibility first.
///
/// # Errors
///
/// Returns a database error if the case's clip references cannot be read.
pub async fn case_narration_hashes(
	db: &impl Read,
	case: Id<Case>,
	text_hashes: &[&str],
) -> leptoskit_db::Result<BTreeMap<String, String>> {
	let links = CaseWalkthroughAudio::query()
		.filter(|link| link.case_id.eq(case) & link.text_hash.in_list(text_hashes.iter().copied()))
		.all(db)
		.await?;

	if links.is_empty() {
		return Ok(BTreeMap::new());
	}

	let clips: BTreeMap<_, _> = WalkthroughAudio::query()
		.filter(|clip| {
			clip.id.in_list(links.iter().map(|link| link.clip_id)) & clip.audio.is_not_null()
		})
		.shape::<ClipAddress>()
		.all(db)
		.await?
		.into_iter()
		.filter_map(|clip| clip.audio_hash.map(|hash| (clip.id, hash)))
		.collect();

	Ok(links
		.into_iter()
		.filter_map(|link| {
			clips
				.get(&link.clip_id)
				.map(|hash| (link.text_hash, hash.clone()))
		})
		.collect())
}

/// Inputs shared by the preview and confirmation transactions.
pub struct NarrationRequest<'a> {
	pub owner: Id<Account>,
	pub case: Id<Case>,
	pub revision: &'a str,
	pub synthesis: &'a str,
	pub clips: &'a [NarrationClipSpec<'a>],
}

/// The outcome of a preview or confirmation.
pub struct NarrationPreparation {
	pub to_send: i64,
	pub stored: i64,
	pub deferred: BTreeMap<String, i64>,
	pub confirmation: Option<(String, i64)>,
	pub reservation: Option<NarrationReservation>,
}

/// Whether the owner is asking for a quote or using one.
pub enum NarrationApproval<'a> {
	Preview,
	Confirm(&'a str),
}

enum ClipPlan {
	Stored(Id<WalkthroughAudio>),
	Deferred(i64),
	Missing(Id<WalkthroughAudio>),
}

impl ClipClaim {
	fn plan(&self, timestamp: i64) -> ClipPlan {
		if self.audio_hash.is_some() {
			return ClipPlan::Stored(self.id);
		}

		match self.retry_at.into_iter().chain(self.expires_at).max() {
			Some(until) if until > timestamp => ClipPlan::Deferred(until),
			_ => ClipPlan::Missing(self.id),
		}
	}
}

/// Issues a quote or consumes one and reserves the approved work atomically.
///
/// # Errors
///
/// Refuses stale approvals, concurrent jobs, or exhausted budgets.
pub async fn prepare_narration(
	db: &Db,
	request: &NarrationRequest<'_>,
	approval: NarrationApproval<'_>,
	budgets: NarrationBudgets,
) -> Result<NarrationPreparation, NarrationStoreError> {
	let db = db.system(NARRATION_WRITE);
	db.transaction(async |tx| {
		let owner = request.owner;
		let account = owner.to_string();
		let case_value = Value::Uuid(request.case.uuid());
		let timestamp = now().timestamp();
		let case = Case::query()
			.filter(|row| row.id.eq(request.case) & row.owner_id.eq(Some(owner)))
			.shape::<crate::ReadCase>()
			.first(tx)
			.await?;
		let revision = case
			.and_then(|row| row.document.ok())
			.and_then(|document| document.revision().ok());

		if revision.as_deref() != Some(request.revision) {
			return Ok(Err(NarrationStoreError::ConfirmationRequired));
		}

		let existing: BTreeMap<_, _> = WalkthroughAudio::query()
			.filter(|clip| clip.account.eq(account.as_str()) & clip.hash.in_list(request.clips.iter().map(|spec| spec.hash)))
			.shape::<ClipClaim>()
			.all(tx)
			.await?
			.into_iter()
			.map(|clip| (clip.hash.clone(), clip))
			.collect();
		let mut binding = format!("{}:{}", request.revision, request.synthesis);
		let mut plan = Vec::with_capacity(request.clips.len());
		let mut result = NarrationPreparation {
			to_send: 0,
			stored: 0,
			deferred: BTreeMap::new(),
			confirmation: None,
			reservation: None,
		};

		for spec in request.clips {
			let state = existing.get(spec.hash).map_or_else(
				|| ClipPlan::Missing(Id::new()),
				|clip| clip.plan(timestamp),
			);
			match state {
				ClipPlan::Stored(_) => {
					result.stored += spec.characters;
					binding.push_str(":stored");
				}
				ClipPlan::Deferred(until) => {
					result.deferred.insert(spec.hash.to_owned(), until);
					let _ = write!(binding, ":deferred:{until}");
				}
				ClipPlan::Missing(_) => {
					result.to_send += spec.characters;
					binding.push_str(":missing");
				}
			}
			plan.push(state);
		}

		let _ = write!(binding, ":{}:{}", result.to_send, result.stored);
		let binding = Value::Text(narration_text_hash(&binding));

		match approval {
			NarrationApproval::Preview => {
				let tokens = tx.fetch(Statement {
					sql: "SELECT lower(hex(randomblob(32)))".to_owned(),
					args: Vec::new(),
				}).await?;
				let [row] = tokens.as_slice() else { return Err(bad_store("expected confirmation token")); };
				let [Value::Text(token)] = row.as_slice() else { return Err(bad_store("invalid confirmation token")); };
				let expires_at = timestamp + CONFIRMATION_SECONDS;
				execute(tx,
					"INSERT INTO walkthrough_narration_confirmations (id, account, case_id, token, binding, expires_at)
					 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
					 ON CONFLICT(account, case_id) DO UPDATE SET token = excluded.token,
					 binding = excluded.binding, expires_at = excluded.expires_at",
					vec![Value::Uuid(Id::<NarrationConfirmation>::new().uuid()), Value::Text(account), case_value,
						Value::Text(token.clone()), binding, Value::Int(expires_at)],
				).await?;
				result.confirmation = Some((token.clone(), expires_at));
			}
			NarrationApproval::Confirm(token) => {
				// Read the named approval before deleting it. A wrong caller or token
				// cannot consume someone else's preview.
				let grant = NarrationConfirmation::query()
					.filter(|row| row.account.eq(account.as_str()) & row.case_id.eq(request.case) & row.token.eq(token))
					.first(tx).await?;
				let Some(grant) = grant else { return Ok(Err(NarrationStoreError::ConfirmationRequired)); };
				execute(tx, "DELETE FROM walkthrough_narration_confirmations WHERE id = ?1",
					vec![Value::Uuid(grant.id.uuid())]).await?;
				if grant.expires_at <= timestamp || Value::Text(grant.binding) != binding {
					return Ok(Err(NarrationStoreError::ConfirmationRequired));
				}

				let lease = NarrationLease::query()
					.filter(|row| row.account.eq(owner) & row.expires_at.gt(timestamp))
					.first(tx).await?;
				if lease.is_some() {
					return Ok(Err(NarrationStoreError::AccountBusy));
				}

				// Commit token consumption for ordinary refusals, before any job
				// writes. Database failures still roll the transaction back.
				match check_budget(tx, owner, result.to_send, budgets).await {
					Ok(_) => {}
					Err(NarrationStoreError::Database(error)) => return Err(error),
					Err(error) => return Ok(Err(error)),
				}
					result.reservation = Some(reserve(tx, request, plan).await?);
			}
		}

		Ok(Ok(result))
	}).await?
}

async fn reserve(
	tx: &Tx,
	request: &NarrationRequest<'_>,
	plan: Vec<ClipPlan>,
) -> leptoskit_db::Result<NarrationReservation> {
	let owner = request.owner;
	let id = Id::<NarrationLease>::new();
	let token = id.to_string();
	execute(tx,
		"INSERT INTO walkthrough_narration_leases (id, account, token, expires_at)
		 VALUES (?1, ?2, ?3, unixepoch() + 600)
		 ON CONFLICT(account) DO UPDATE SET token = excluded.token, expires_at = excluded.expires_at",
		vec![Value::Uuid(id.uuid()), Value::Uuid(owner.uuid()), Value::Text(token.clone())],
	).await?;
	let mut reserved = Vec::with_capacity(request.clips.len());
	for (spec, state) in request.clips.iter().zip(plan) {
		let clip = match state {
			ClipPlan::Stored(id) => {
				link_recording(tx, request.case, spec.text_hash.to_owned(), id).await?;
				None
			}
			ClipPlan::Deferred(_) => None,
			ClipPlan::Missing(id) => {
				execute(
					tx,
					"INSERT INTO walkthrough_audio
					 (id, account, hash, voice_id, model, output_format, characters, attempted, claim, expires_at)
					 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, unixepoch() + 600)
					 ON CONFLICT(account, hash) DO UPDATE SET claim = excluded.claim,
					 attempted = 0, expires_at = excluded.expires_at",
					vec![
						Value::Uuid(id.uuid()),
						Value::Text(owner.to_string()),
						Value::Text(spec.hash.to_owned()),
						Value::Text(spec.voice_id.to_owned()),
						Value::Text(spec.model.to_owned()),
						Value::Text(spec.output_format.to_owned()),
						Value::Int(spec.characters),
						Value::Text(token.clone()),
					],
				)
				.await?;
				Some(id)
			}
		};
		reserved.push(clip);
	}
	Ok(NarrationReservation {
		token,
		owner,
		clips_to_generate: reserved,
	})
}

impl NarrationReservation {
	/// Records an attempt and charges today's ledger before any request is made.
	///
	/// # Errors
	///
	/// Refuses expired claims or exhausted budgets and reports database failures.
	pub async fn begin_clip(
		&self,
		db: &Db,
		id: Id<WalkthroughAudio>,
		characters: i64,
		budgets: NarrationBudgets,
	) -> Result<(), NarrationStoreError> {
		db.system(NARRATION_WRITE)
			.transaction(async |tx| {
				let rows = execute(
					tx,
					"UPDATE walkthrough_audio SET attempted = 1, retry_at = unixepoch() + ?3
					 WHERE id = ?1 AND claim = ?2 AND NOT attempted AND expires_at > unixepoch()
					   AND EXISTS (SELECT 1 FROM walkthrough_narration_leases
					               WHERE token = ?2 AND expires_at > unixepoch())",
					vec![Value::Uuid(id.uuid()), Value::Text(self.token.clone()), Value::Int(RETRY_SECONDS)],
				)
				.await?;

				if rows != 1 {
					return Err(NarrationStoreError::Expired);
				}

				let used = tx.fetch(Statement {
					sql: "SELECT coalesce(sum(length(audio)), 0) +
					             count(CASE WHEN attempted AND expires_at > unixepoch() AND audio IS NULL THEN 1 END) * ?1
					      FROM walkthrough_audio".to_owned(),
					args: vec![Value::Int(budgets.max_clip_bytes)],
				}).await?;
				let [row] = used.as_slice() else { return Err(bad_store("expected storage usage").into()); };
				let [Value::Int(bytes)] = row.as_slice() else { return Err(bad_store("invalid storage usage").into()); };
				if *bytes > budgets.storage {
					return Err(NarrationStoreError::StorageFull(budgets.storage));
				}

				let day = check_budget(tx, self.owner, characters, budgets).await?;
				execute(tx,
					"INSERT INTO walkthrough_narration_usage (id, day, account, characters)
					 VALUES (?1, ?2, ?3, ?4)
					 ON CONFLICT(day, account) DO UPDATE SET characters = characters + excluded.characters",
					vec![
						Value::Uuid(Id::<NarrationUsage>::new().uuid()), Value::Text(day),
						Value::Text(self.owner.to_string()), Value::Int(characters),
					],
				).await?;
				Ok(())
			})
			.await
	}

	/// Completes an object without ever overwriting successfully stored bytes.
	///
	/// # Errors
	///
	/// Reports a missing reservation or database failure.
	pub async fn complete_clip(
		&self,
		db: &Db,
		id: Id<WalkthroughAudio>,
		audio_hash: String,
		audio: Vec<u8>,
	) -> Result<(), NarrationStoreError> {
		let rows = execute(
			&db.system(NARRATION_WRITE),
			"UPDATE walkthrough_audio SET audio = ?1, audio_hash = ?4, claim = NULL,
			 expires_at = NULL, retry_at = NULL, unreferenced_since = unixepoch()
			 WHERE id = ?2 AND claim = ?3 AND attempted AND audio IS NULL AND expires_at > unixepoch()",
			vec![
				Value::Bytes(audio),
				Value::Uuid(id.uuid()),
				Value::Text(self.token.clone()),
				Value::Text(audio_hash),
			],
		)
		.await?;

		if rows != 1 {
			return Err(NarrationStoreError::Expired);
		}

		Ok(())
	}

	/// Lets a later job try again after the provider explicitly refused synthesis.
	///
	/// # Errors
	///
	/// Returns a database error if the refusal cannot be recorded.
	pub async fn decline_clip(
		&self,
		db: &Db,
		id: Id<WalkthroughAudio>,
	) -> leptoskit_db::Result<()> {
		execute(
			&db.system(NARRATION_WRITE),
			"UPDATE walkthrough_audio SET attempted = 0, retry_at = NULL
			 WHERE id = ?1 AND claim = ?2 AND audio IS NULL",
			vec![Value::Uuid(id.uuid()), Value::Text(self.token.clone())],
		)
		.await?;
		Ok(())
	}

	/// Releases the account and any clips that were never sent.
	///
	/// # Errors
	///
	/// Returns a database error. If cleanup fails, the unsent claims expire.
	pub async fn finish(&self, db: &Db) -> leptoskit_db::Result<()> {
		db.system(NARRATION_WRITE)
			.transaction(async |tx| {
				execute(
					tx,
					"DELETE FROM walkthrough_audio WHERE claim = ?1 AND NOT attempted",
					vec![Value::Text(self.token.clone())],
				)
				.await?;
				execute(
					tx,
					"UPDATE walkthrough_audio SET claim = NULL, expires_at = NULL WHERE claim = ?1 AND attempted",
					vec![Value::Text(self.token.clone())],
				)
				.await?;
				execute(
					tx,
					"DELETE FROM walkthrough_narration_leases WHERE account = ?1 AND token = ?2",
					vec![
						Value::Uuid(self.owner.uuid()),
						Value::Text(self.token.clone()),
					],
				)
				.await?;
				Ok(())
			})
			.await
	}
}

/// Attaches a completed object to exact playback text in the case.
///
/// The caller has to verify ownership first.
///
/// # Errors
///
/// A database error, for example if the case no longer exists.
pub async fn attach_narration(
	db: &Db,
	case: Id<Case>,
	owner: Id<Account>,
	text_hash: String,
	clip: Id<WalkthroughAudio>,
) -> leptoskit_db::Result<()> {
	db.system(NARRATION_WRITE)
		.transaction(async |tx| {
			let row = Case::query()
				.filter(|row| row.id.eq(case) & row.owner_id.eq(Some(owner)))
				.shape::<crate::ReadCase>()
				.first(tx)
				.await?;
			let Some(document) = row.and_then(|row| row.document.ok()) else {
				return Ok(());
			};
			let hashes = playable_text_hashes(&document)?;
			if !hashes.contains(&text_hash) {
				return Ok(());
			}

			link_recording(tx, case, text_hash, clip).await
		})
		.await
}

async fn link_recording(
	tx: &Tx,
	case: Id<Case>,
	text_hash: String,
	clip: Id<WalkthroughAudio>,
) -> leptoskit_db::Result<()> {
	NewCaseWalkthroughAudio {
		case_id: case,
		text_hash,
		clip_id: clip,
	}
	.upsert(tx, |row| (row.case_id, row.text_hash))
	.await?;
	execute(
		tx,
		"UPDATE walkthrough_audio SET unreferenced_since = NULL WHERE id = ?1",
		vec![Value::Uuid(clip.uuid())],
	)
	.await?;
	Ok(())
}

fn playable_text_hashes(
	document: &plumb_shared::case::CaseDocument,
) -> leptoskit_db::Result<Vec<String>> {
	let playback = document
		.walkthrough_playback()
		.map_err(crate::records::case_field_error)?;
	Ok(playback.map_or_else(Vec::new, |playback| {
		playback
			.steps
			.iter()
			.flat_map(PlaybackStep::spoken_units)
			.map(|unit| narration_text_hash(&unit.text))
			.collect()
	}))
}

pub(crate) async fn prune_case_links(
	tx: &impl Connection,
	case: &Case,
) -> leptoskit_db::Result<()> {
	let hashes = playable_text_hashes(&case.document.0)?;
	let mut sql = "DELETE FROM case_walkthrough_audio WHERE case_id = ?".to_owned();
	if !hashes.is_empty() {
		let parameters = vec!["?"; hashes.len()].join(", ");
		let _ = write!(sql, " AND text_hash NOT IN ({parameters})");
	}
	let mut args = vec![Value::Uuid(case.id.uuid())];
	args.extend(hashes.into_iter().map(Value::Text));
	execute(tx, &sql, args).await?;
	execute(
		tx,
		"DELETE FROM walkthrough_narration_confirmations WHERE case_id = ?1",
		vec![Value::Uuid(case.id.uuid())],
	)
	.await?;
	Ok(())
}

/// Marks orphaned recordings and deletes those past the seven-day grace period.
///
/// # Errors
///
/// Returns a database error if maintenance cannot complete.
pub async fn collect_narration(db: &Db) -> leptoskit_db::Result<()> {
	db.system(NARRATION_WRITE).transaction(async |tx| {
		execute(tx, "UPDATE walkthrough_audio SET unreferenced_since = unixepoch()
			WHERE audio IS NOT NULL AND unreferenced_since IS NULL
			AND NOT EXISTS (SELECT 1 FROM case_walkthrough_audio WHERE clip_id = walkthrough_audio.id)", vec![]).await?;
		execute(tx, "DELETE FROM walkthrough_audio WHERE audio IS NOT NULL AND unreferenced_since <= unixepoch() - ?1
			AND NOT EXISTS (SELECT 1 FROM case_walkthrough_audio WHERE clip_id = walkthrough_audio.id)",
			vec![Value::Int(ORPHAN_SECONDS)]).await?;
		execute(tx, "DELETE FROM walkthrough_narration_confirmations WHERE expires_at <= unixepoch()", vec![]).await?;
		execute(tx, "DELETE FROM walkthrough_audio WHERE audio IS NULL
			AND coalesce(retry_at, 0) <= unixepoch() AND coalesce(expires_at, 0) <= unixepoch()", vec![]).await?;
		Ok(())
	}).await
}

async fn check_budget(
	tx: &Tx,
	owner: Id<Account>,
	characters: i64,
	budgets: NarrationBudgets,
) -> Result<String, NarrationStoreError> {
	let rows = tx.fetch(Statement {
		sql: "SELECT date('now'), coalesce(sum(CASE WHEN account = ?1 THEN characters ELSE 0 END), 0),
		       coalesce(sum(characters), 0)
		       FROM walkthrough_narration_usage WHERE day = date('now')".to_owned(),
		args: vec![Value::Text(owner.to_string())],
	}).await?;
	let [row] = rows.as_slice() else {
		return Err(DbError::from(DecodeError::custom("expected a narration usage row")).into());
	};
	let [Value::Text(day), Value::Int(account), Value::Int(server)] = row.as_slice() else {
		return Err(DbError::from(DecodeError::custom("invalid narration usage row")).into());
	};

	if characters > 0 && account.saturating_add(characters) > budgets.account {
		return Err(NarrationStoreError::AccountBudget(budgets.account));
	}

	if characters > 0 && server.saturating_add(characters) > budgets.server {
		return Err(NarrationStoreError::ServerBudget(budgets.server));
	}

	Ok(day.clone())
}

async fn execute(tx: &impl Connection, sql: &str, args: Vec<Value>) -> leptoskit_db::Result<u64> {
	tx.execute(Statement {
		sql: sql.to_owned(),
		args,
	})
	.await
}

fn bad_store(message: &str) -> DbError {
	DecodeError::custom(message).into()
}
