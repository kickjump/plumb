use std::collections::BTreeMap;
use std::collections::BTreeSet;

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

use super::Case;
use super::CaseWalkthroughAudio;
use super::NarrationLease;
use super::NarrationUsage;
use super::NewCaseWalkthroughAudio;
use super::WalkthroughAudio;

const NARRATION_WRITE: &str = "reserve or store owner-requested walkthrough speech";

/// Provider request metadata retained with the audio.
pub struct NarrationClipSpec<'a> {
	/// Address of the full synthesis request.
	pub hash: &'a str,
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
}

/// A job's exclusive reservation of a set of clips.
pub struct NarrationReservation {
	token: String,
	owner: Id<Account>,
	/// Clip IDs in the same order as the request specifications.
	pub clips: Vec<ReservedClip>,
}

/// A stored or reserved clip.
pub struct ReservedClip {
	/// Object to attach to the case after it is available.
	pub id: Id<WalkthroughAudio>,
	/// Whether this job needs to contact the provider for the clip.
	pub generate: bool,
}

/// Why no further synthesis can take place.
#[derive(Debug, thiserror::Error)]
pub enum NarrationStoreError {
	/// An account may run one job at a time.
	#[error("this account already has a narration job running")]
	AccountBusy,
	/// Another job already reserved one of the same clips.
	#[error("one of these clips is already being narrated")]
	ClipBusy,
	/// An attempted request has no saved audio and could have been charged.
	#[error("a previous attempt could not save this clip and may have been charged")]
	ClipAttempted,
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
	hash: String,
}

#[derive(Shape)]
#[db(from = WalkthroughAudio)]
struct ClipClaim {
	id: Id<WalkthroughAudio>,
	hash: String,
	attempted: bool,
	claim: Option<String>,
	expires_at: Option<i64>,
}

/// Request hashes that already have audio in the global store.
///
/// # Errors
///
/// Returns a database error if audio availability cannot be read.
pub async fn stored_narration_hashes(
	db: &impl Read,
	hashes: &[&str],
) -> leptoskit_db::Result<BTreeSet<String>> {
	let rows = WalkthroughAudio::query()
		.filter(|clip| clip.hash.in_list(hashes.iter().copied()) & clip.audio.is_not_null())
		.shape::<ClipAddress>()
		.all(db)
		.await?;

	Ok(rows.into_iter().map(|row| row.hash).collect())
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
		.map(|clip| (clip.id, clip.hash))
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

/// Reserves one job for the account and exclusive generation of each missing clip.
///
/// The caller must have authorized the job against the case already.
///
/// # Errors
///
/// Refuses concurrent jobs or exhausted budgets and reports database failures.
pub async fn reserve_narration(
	db: &Db,
	owner: Id<Account>,
	clips: &[NarrationClipSpec<'_>],
	budgets: NarrationBudgets,
) -> Result<NarrationReservation, NarrationStoreError> {
	let db = db.system(NARRATION_WRITE);
	let job_id = Id::<NarrationLease>::new();
	let token = job_id.to_string();

	let reserved = db
		.transaction(async |tx| {
			// The insert takes SQLite's write lock before we read clip claims or quotas.
			// The handler's overall timeout is shorter than this crash-recovery lease.
			let rows = execute(
				tx,
				"INSERT INTO walkthrough_narration_leases (id, account, token, expires_at)
			 VALUES (?1, ?2, ?3, unixepoch() + 600)
			 ON CONFLICT(account) DO UPDATE SET token = excluded.token, expires_at = excluded.expires_at
			 WHERE walkthrough_narration_leases.expires_at <= unixepoch()",
				vec![
					Value::Uuid(job_id.uuid()),
					Value::Uuid(owner.uuid()),
					Value::Text(token.clone()),
				],
			)
			.await?;

			if rows == 0 {
				return Err(NarrationStoreError::AccountBusy);
			}

			let known: BTreeMap<_, _> = WalkthroughAudio::query()
				.filter(|clip| clip.hash.in_list(clips.iter().map(|spec| spec.hash)))
				.shape::<ClipClaim>()
				.all(tx)
				.await?
				.into_iter()
				.map(|clip| (clip.hash.clone(), clip))
				.collect();
			let mut reserved = Vec::with_capacity(clips.len());
			let mut missing_characters = 0;

			for spec in clips {
				let existing = known.get(spec.hash);

				if let Some(clip) = existing {
					if clip.attempted && clip.claim.is_none() {
						reserved.push(ReservedClip {
							id: clip.id,
							generate: false,
						});
						continue;
					}

					if clip.attempted
						&& clip
							.expires_at
							.is_none_or(|until| until <= now().timestamp())
					{
						return Err(NarrationStoreError::ClipAttempted);
					}
				}

				let id = existing.map_or_else(Id::new, |clip| clip.id);
				let rows = execute(tx,
				"INSERT INTO walkthrough_audio
				 (id, hash, voice_id, model, output_format, characters, attempted, claim, expires_at)
				 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, unixepoch() + 600)
				 ON CONFLICT(hash) DO UPDATE SET claim = excluded.claim, expires_at = excluded.expires_at
				 WHERE NOT walkthrough_audio.attempted AND walkthrough_audio.expires_at <= unixepoch()",
				vec![
					Value::Uuid(id.uuid()), Value::Text(spec.hash.to_owned()),
					Value::Text(spec.voice_id.to_owned()), Value::Text(spec.model.to_owned()),
					Value::Text(spec.output_format.to_owned()), Value::Int(spec.characters),
					Value::Text(token.clone()),
				],
			).await?;

				if rows == 0 {
					return Err(NarrationStoreError::ClipBusy);
				}

				missing_characters += spec.characters;
				reserved.push(ReservedClip { id, generate: true });
			}

			check_budget(tx, owner, missing_characters, budgets).await?;
			Ok(reserved)
		})
		.await?;

	Ok(NarrationReservation {
		token,
		owner,
		clips: reserved,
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
					"UPDATE walkthrough_audio SET attempted = 1
					 WHERE id = ?1 AND claim = ?2 AND NOT attempted AND expires_at > unixepoch()
					   AND EXISTS (SELECT 1 FROM walkthrough_narration_leases
					               WHERE token = ?2 AND expires_at > unixepoch())",
					vec![Value::Uuid(id.uuid()), Value::Text(self.token.clone())],
				)
				.await?;

				if rows != 1 {
					return Err(NarrationStoreError::Expired);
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
		audio: Vec<u8>,
	) -> Result<(), NarrationStoreError> {
		let rows = execute(
			&db.system(NARRATION_WRITE),
			"UPDATE walkthrough_audio SET audio = ?1, claim = NULL, expires_at = NULL
			 WHERE id = ?2 AND claim = ?3 AND attempted AND audio IS NULL",
			vec![
				Value::Bytes(audio),
				Value::Uuid(id.uuid()),
				Value::Text(self.token.clone()),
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
			"UPDATE walkthrough_audio SET attempted = 0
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
					"UPDATE walkthrough_audio SET expires_at = NULL WHERE claim = ?1 AND attempted",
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
	text_hash: String,
	clip: Id<WalkthroughAudio>,
) -> leptoskit_db::Result<()> {
	NewCaseWalkthroughAudio {
		case_id: case,
		text_hash,
		clip_id: clip,
	}
	.upsert(&db.system(NARRATION_WRITE), |row| {
		(row.case_id, row.text_hash)
	})
	.await?;
	Ok(())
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
