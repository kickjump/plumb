//! The operations behind every CLI command and MCP tool. Both front ends call these and return
//! their results unchanged, so a person can reproduce anything an agent did.

use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use plumb_core::World;
use plumb_core::model::Account;
use plumb_core::model::BlindSpot;
use plumb_core::model::Case;
use plumb_core::model::Comparison;
use plumb_core::model::Declared;
use plumb_core::model::Evidence;
use plumb_core::model::SceneSpec;
use plumb_core::model::Verdict;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

/// Environment variable naming the cases directory.
pub const CASES_ENV: &str = "PLUMB_CASES";

/// A directory of cases: `<root>/<case-id>/case.json`, with accounts in `accounts/`.
#[derive(Debug, Clone)]
pub struct Library {
	root: PathBuf,
}

/// One line of `plumb case list`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaseSummary {
	/// Case id.
	pub id: String,
	/// Headline.
	pub title: String,
	/// Where.
	pub place_name: String,
	/// Shown wherever the case is shown.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub disclaimer: Option<String>,
	/// Number of claims.
	pub claims: usize,
	/// Accounts to test.
	pub accounts: Vec<AccountSummary>,
}

/// An account's id and title.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
	/// Account id.
	pub id: String,
	/// What it claims.
	pub title: String,
}

/// A case with the directory its relative paths resolve against.
pub struct Loaded {
	/// The case.
	pub case: Case,
	/// Its directory.
	pub dir: PathBuf,
}

impl Loaded {
	/// The case's accounts: those listed in the case plus any in `accounts/`, by id.
	///
	/// # Errors
	///
	/// When an account file is unreadable or invalid.
	pub fn accounts(&self) -> Result<Vec<Account>> {
		let mut accounts = self.case.accounts.clone();
		let dir = self.dir.join("accounts");
		if dir.is_dir() {
			let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)?
				.filter_map(|entry| entry.ok().map(|e| e.path()))
				.filter(|path| path.extension().is_some_and(|ext| ext == "json"))
				.collect();
			paths.sort();
			for path in paths {
				let account = read_account(&path)?;
				if !accounts.iter().any(|a| a.id == account.id) {
					accounts.push(account);
				}
			}
		}
		Ok(accounts)
	}

	/// Loads everything physical the case references.
	///
	/// # Errors
	///
	/// When a referenced file is missing or malformed.
	pub fn world(&self) -> Result<World> {
		Ok(World::load(&self.case, |path| {
			std::fs::read_to_string(self.dir.join(path)).map_err(|error| error.to_string())
		})?)
	}
}

impl Library {
	/// Uses `root` if given, then `$PLUMB_CASES`, then the nearest `cases/` directory at or
	/// above the working directory.
	///
	/// # Errors
	///
	/// When no cases directory can be found.
	pub fn discover(root: Option<PathBuf>) -> Result<Self> {
		if let Some(root) = root.or_else(|| std::env::var_os(CASES_ENV).map(PathBuf::from)) {
			return Ok(Self { root });
		}
		let mut dir = std::env::current_dir().context("cannot read the working directory")?;
		loop {
			let candidate = dir.join("cases");
			if candidate.is_dir() {
				return Ok(Self { root: candidate });
			}
			if !dir.pop() {
				bail!("no cases directory found: pass --cases or set {CASES_ENV}");
			}
		}
	}

	/// The cases directory.
	pub fn root(&self) -> &Path {
		&self.root
	}

	/// Every case in the library, sorted by id.
	///
	/// # Errors
	///
	/// When the directory or a case file cannot be read.
	pub fn list(&self) -> Result<Vec<CaseSummary>> {
		let mut summaries = Vec::new();
		for entry in std::fs::read_dir(&self.root)
			.with_context(|| format!("cannot read {}", self.root.display()))?
		{
			let path = entry?.path();
			if !path.join("case.json").is_file() {
				continue;
			}
			let Some(id) = path.file_name().and_then(|n| n.to_str()) else {
				continue;
			};
			let loaded = self.case(id)?;
			let accounts = loaded.accounts()?;
			summaries.push(CaseSummary {
				id: loaded.case.id.clone(),
				title: loaded.case.title.clone(),
				place_name: loaded.case.place_name.clone(),
				disclaimer: loaded.case.disclaimer.clone(),
				claims: loaded.case.claims.len(),
				accounts: accounts
					.into_iter()
					.map(|a| {
						AccountSummary {
							id: a.id,
							title: a.title,
						}
					})
					.collect(),
			});
		}
		summaries.sort_by(|a, b| a.id.cmp(&b.id));
		Ok(summaries)
	}

	/// Loads `<root>/<id>/case.json`.
	///
	/// # Errors
	///
	/// When the case does not exist or is not valid contract JSON.
	pub fn case(&self, id: &str) -> Result<Loaded> {
		if id.is_empty() || id.contains(['/', '\\', '.']) {
			bail!("invalid case id {id:?}");
		}
		let dir = self.root.join(id);
		let path = dir.join("case.json");
		let text = std::fs::read_to_string(&path)
			.with_context(|| format!("no case {id:?} in {}", self.root.display()))?;
		let case: Case = serde_json::from_str(&text)
			.with_context(|| format!("{} is not a valid case", path.display()))?;
		Ok(Loaded { case, dir })
	}

	/// Resolves `spec`: a path to an account JSON file, or `<case>/<account>`.
	///
	/// # Errors
	///
	/// When the file or account does not exist.
	pub fn account(&self, spec: &str) -> Result<Account> {
		let path = Path::new(spec);
		if path.extension().is_some_and(|ext| ext == "json") || path.is_file() {
			return read_account(path);
		}
		let Some((case_id, account_id)) = spec.split_once('/') else {
			bail!("expected an account file or <case>/<account>, got {spec:?}");
		};
		self.find_account(case_id, account_id)
	}

	/// The account `account_id` of case `case_id`.
	///
	/// # Errors
	///
	/// When the case or account does not exist.
	pub fn find_account(&self, case_id: &str, account_id: &str) -> Result<Account> {
		let loaded = self.case(case_id)?;
		loaded
			.accounts()?
			.into_iter()
			.find(|a| a.id == account_id)
			.with_context(|| format!("case {case_id:?} has no account {account_id:?}"))
	}

	/// Tests one account.
	///
	/// # Errors
	///
	/// When the case cannot be loaded or the account does not fit it.
	pub fn test(&self, account: &Account) -> Result<Verdict> {
		let loaded = self.case(&account.case_id)?;
		let world = loaded.world()?;
		Ok(plumb_core::evaluate(&loaded.case, account, &world)?.verdict)
	}

	/// Ranks accounts of one case; all of the case's accounts when `accounts` is empty.
	///
	/// # Errors
	///
	/// When the case cannot be loaded or an account does not fit it.
	pub fn compare(&self, case_id: &str, accounts: Vec<Account>) -> Result<Comparison> {
		let loaded = self.case(case_id)?;
		let accounts = if accounts.is_empty() {
			loaded.accounts()?
		} else {
			accounts
		};
		let world = loaded.world()?;
		Ok(plumb_core::compare(&loaded.case, &accounts, &world)?)
	}

	/// Periods no observation covers.
	///
	/// # Errors
	///
	/// When the case cannot be loaded.
	pub fn gaps(&self, case_id: &str) -> Result<Vec<BlindSpot>> {
		let loaded = self.case(case_id)?;
		let world = loaded.world()?;
		Ok(plumb_core::evaluate::blind_spots(&loaded.case, &world))
	}

	/// The reenactment scene for an account, with stage paths made absolute so a renderer can
	/// find them from anywhere.
	///
	/// # Errors
	///
	/// When the account cannot be tested or the case has nothing to draw on.
	pub fn scene(&self, account: &Account) -> Result<SceneSpec> {
		let loaded = self.case(&account.case_id)?;
		let world = loaded.world()?;
		let evaluation = plumb_core::evaluate(&loaded.case, account, &world)?;
		let mut scene = plumb_core::build_scene(&loaded.case, account, &evaluation)?;
		let absolute = |path: &str| {
			loaded
				.dir
				.join(path)
				.canonicalize()
				.map(|p| p.display().to_string())
		};
		match &mut scene.stage {
			plumb_core::model::Stage::Streets { streets } => *streets = absolute(streets)?,
			plumb_core::model::Stage::Terrain { incident } => *incident = absolute(incident)?,
		}
		Ok(scene)
	}

	/// Stores a file as evidence in the case: copied under `evidence/` by its SHA-256 and recorded
	/// in `case.json`. Only the integrity rung runs locally; the platform runs the rest.
	///
	/// # Errors
	///
	/// When the file or case cannot be read or written.
	pub fn add_evidence(&self, case_id: &str, file: &Path, declared: Declared) -> Result<Evidence> {
		let mut loaded = self.case(case_id)?;
		let bytes =
			std::fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
		let mut evidence = crate::evidence::describe(case_id, file, &bytes, declared)?;
		if let Some(existing) = loaded
			.case
			.evidence
			.iter()
			.find(|e| e.sha256 == evidence.sha256)
		{
			evidence.duplicate_of = Some(existing.sha256.clone());
			return Ok(evidence);
		}
		let store = loaded.dir.join("evidence");
		std::fs::create_dir_all(&store)?;
		let extension = file.extension().and_then(|e| e.to_str()).unwrap_or("bin");
		std::fs::write(
			store.join(format!("{}.{extension}", evidence.sha256)),
			&bytes,
		)?;
		loaded.case.evidence.push(evidence.clone());
		let mut text = serde_json::to_string_pretty(&loaded.case)?;
		text.push('\n');
		std::fs::write(loaded.dir.join("case.json"), text)?;
		Ok(evidence)
	}
}

fn read_account(path: &Path) -> Result<Account> {
	let text =
		std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
	serde_json::from_str(&text)
		.with_context(|| format!("{} is not a valid account", path.display()))
}
