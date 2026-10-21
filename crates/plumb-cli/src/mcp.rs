//! `plumb mcp`: the same operations as the CLI, served to AI agents over stdio.

use std::path::PathBuf;

use plumb_core::model::Account;
use plumb_core::model::BlindSpot;
use plumb_core::model::Case;
use plumb_core::model::Comparison;
use plumb_core::model::Declared;
use plumb_core::model::Evidence;
use plumb_core::model::SceneSpec;
use plumb_core::model::Verdict;
use rmcp::ErrorData;
use rmcp::RoleServer;
use rmcp::ServerHandler;
use rmcp::ServiceExt;
use rmcp::handler::server::wrapper::Json;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::Implementation;
use rmcp::model::ListResourcesResult;
use rmcp::model::PaginatedRequestParams;
use rmcp::model::ReadResourceRequestParams;
use rmcp::model::ReadResourceResponse;
use rmcp::model::ReadResourceResult;
use rmcp::model::Resource;
use rmcp::model::ResourceContents;
use rmcp::model::ServerCapabilities;
use rmcp::model::ServerConfig;
use rmcp::service::RequestContext;
use rmcp::tool;
use rmcp::tool_handler;
use rmcp::tool_router;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::library::CaseSummary;
use crate::library::Library;

const INSTRUCTIONS: &str = "Plumb tests accounts of real events against physics, terrain and \
satellite records. Start with list_cases and open_case. Write an account (a set of claims the \
case already has, plus your own hypotheses) and call test_account: every check comes back graded \
holds, strained, breaks or unverifiable, with the numbers and assumptions behind it. Use \
compare_accounts to rank competing theories by how much evidence contradicts them, and \
blind_spots to see what nobody observed. Plumb never says what is true, only which accounts \
survive the evidence. Describe subjects as roles (\"the suspect\"), never named private people. \
Quote findings with their assumptions.";

/// The MCP server: a library of cases, and the platform to send evidence to, if any.
#[derive(Clone)]
pub struct PlumbServer {
	library: Library,
	api: Option<String>,
}

/// Either an account already in the case, or one written by the caller.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountInput {
	/// Case id, with `accountId`, to test an account the case already has.
	#[serde(default)]
	pub case_id: Option<String>,
	/// Account id within the case.
	#[serde(default)]
	pub account_id: Option<String>,
	/// A complete account to test instead, e.g. a new theory. Its `caseId` picks the case.
	#[serde(default)]
	pub account: Option<Account>,
}

/// A case id.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaseInput {
	/// Case id from `list_cases`.
	pub case_id: String,
}

/// Accounts to rank.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CompareInput {
	/// Case id.
	pub case_id: String,
	/// Ids of the case's accounts to include. Empty with no `accounts` means all of them.
	#[serde(default)]
	pub account_ids: Vec<String>,
	/// Extra accounts written by the caller.
	#[serde(default)]
	pub accounts: Vec<Account>,
}

/// A file to add as evidence.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceInput {
	/// Case id.
	pub case_id: String,
	/// Path to the file on this machine.
	pub path: PathBuf,
	/// What the uploader says about it. Never trusted on its own.
	#[serde(default)]
	pub declared: Declared,
}

/// What to render and where.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RenderInput {
	/// The account to reenact.
	#[serde(flatten)]
	pub account: AccountInput,
	/// Output `.mp4` path on this machine.
	pub output: PathBuf,
}

/// Every case in the library.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CaseList {
	/// One summary per case.
	pub cases: Vec<CaseSummary>,
}

/// Unobserved periods of a case.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BlindSpots {
	/// The case.
	pub case_id: String,
	/// Gaps no observation covers.
	pub blind_spots: Vec<BlindSpot>,
}

/// A finished reenactment.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Rendered {
	/// Path of the MP4.
	pub output: String,
	/// The scene it was drawn from.
	pub scene: SceneSpec,
}

type ToolResult<T> = Result<Json<T>, String>;

fn failed(error: &anyhow::Error) -> String {
	format!("{error:#}")
}

impl PlumbServer {
	/// A server over `library`, sending evidence to `api` when given.
	pub fn new(library: Library, api: Option<String>) -> Self {
		Self { library, api }
	}

	fn resolve(&self, input: AccountInput) -> anyhow::Result<Account> {
		match input {
			AccountInput {
				account: Some(account),
				..
			} => Ok(account),
			AccountInput {
				case_id: Some(case_id),
				account_id: Some(account_id),
				..
			} => self.library.find_account(&case_id, &account_id),
			_ => anyhow::bail!("give either `account`, or both `caseId` and `accountId`"),
		}
	}
}

#[tool_router]
impl PlumbServer {
	/// List every case with its accounts.
	#[tool(annotations(read_only_hint = true))]
	fn list_cases(&self) -> ToolResult<CaseList> {
		self.library
			.list()
			.map(|cases| Json(CaseList { cases }))
			.map_err(|e| failed(&e))
	}

	/// Load a case: place, window, sources, evidence, claims and accounts.
	#[tool(annotations(read_only_hint = true))]
	fn open_case(&self, Parameters(input): Parameters<CaseInput>) -> ToolResult<Case> {
		self.library
			.case(&input.case_id)
			.map(|loaded| Json(loaded.case))
			.map_err(|e| failed(&e))
	}

	/// Test an account against physics and the evidence. Returns graded checks with numbers and
	/// assumptions, and the case's blind spots.
	#[tool(annotations(read_only_hint = true))]
	fn test_account(&self, Parameters(input): Parameters<AccountInput>) -> ToolResult<Verdict> {
		self.resolve(input)
			.and_then(|account| self.library.test(&account))
			.map(Json)
			.map_err(|e| failed(&e))
	}

	/// Rank competing accounts of one case by how much evidence contradicts them.
	#[tool(annotations(read_only_hint = true))]
	fn compare_accounts(
		&self,
		Parameters(input): Parameters<CompareInput>,
	) -> ToolResult<Comparison> {
		let run = || {
			let mut accounts = input
				.account_ids
				.iter()
				.map(|id| self.library.find_account(&input.case_id, id))
				.collect::<anyhow::Result<Vec<_>>>()?;
			accounts.extend(input.accounts);
			self.library.compare(&input.case_id, accounts)
		};
		run().map(Json).map_err(|e| failed(&e))
	}

	/// Periods no observation covers: claims inside them cannot be tested.
	#[tool(annotations(read_only_hint = true))]
	fn blind_spots(&self, Parameters(input): Parameters<CaseInput>) -> ToolResult<BlindSpots> {
		self.library
			.gaps(&input.case_id)
			.map(|blind_spots| {
				Json(BlindSpots {
					case_id: input.case_id,
					blind_spots,
				})
			})
			.map_err(|e| failed(&e))
	}

	/// The reenactment scene for an account: only what the simulation contains.
	#[tool(annotations(read_only_hint = true))]
	fn build_scene(&self, Parameters(input): Parameters<AccountInput>) -> ToolResult<SceneSpec> {
		self.resolve(input)
			.and_then(|account| self.library.scene(&account))
			.map(Json)
			.map_err(|e| failed(&e))
	}

	/// Add a file to a case as evidence. Returns its hash and provenance checks.
	#[tool]
	fn add_evidence(&self, Parameters(input): Parameters<EvidenceInput>) -> ToolResult<Evidence> {
		let result = match &self.api {
			Some(api) => crate::evidence::upload(api, &input.case_id, &input.path, &input.declared),
			None => {
				self.library
					.add_evidence(&input.case_id, &input.path, input.declared)
			}
		};
		result.map(Json).map_err(|e| failed(&e))
	}

	/// Render an account as a watermarked reenactment MP4 with its verdict card.
	#[tool]
	async fn render_reenactment(
		&self,
		Parameters(input): Parameters<RenderInput>,
	) -> ToolResult<Rendered> {
		let server = self.clone();
		let job = tokio::task::spawn_blocking(move || {
			let account = server.resolve(input.account)?;
			let scene = server.library.scene(&account)?;
			let output =
				crate::render::render(server.library.root(), scene.clone(), &input.output, None)?;
			Ok::<_, anyhow::Error>(Rendered {
				output: output.display().to_string(),
				scene,
			})
		});
		match job.await {
			Ok(result) => result.map(Json).map_err(|e| failed(&e)),
			Err(error) => Err(format!("render task failed: {error}")),
		}
	}
}

#[tool_handler]
#[expect(
	clippy::unused_async_trait_impl,
	reason = "rmcp's #[tool_handler] and the resource handlers are async by trait signature but finish immediately"
)]
impl ServerHandler for PlumbServer {
	fn get_info(&self) -> ServerConfig {
		ServerConfig::new(
			ServerCapabilities::builder()
				.enable_tools()
				.enable_resources()
				.build(),
		)
		.with_server_info(Implementation::new("plumb", plumb_core::ENGINE_VERSION))
		.with_instructions(INSTRUCTIONS)
	}

	async fn list_resources(
		&self,
		_request: Option<PaginatedRequestParams>,
		_context: RequestContext<RoleServer>,
	) -> Result<ListResourcesResult, ErrorData> {
		let cases = self
			.library
			.list()
			.map_err(|e| ErrorData::internal_error(failed(&e), None))?;
		Ok(ListResourcesResult::with_all_items(
			cases
				.into_iter()
				.map(|case| {
					Resource::new(format!("plumb://cases/{}", case.id), case.title)
						.with_description(format!("{} · {} claims", case.place_name, case.claims))
						.with_mime_type("application/json")
				})
				.collect(),
		))
	}

	async fn read_resource(
		&self,
		request: ReadResourceRequestParams,
		_context: RequestContext<RoleServer>,
	) -> Result<ReadResourceResponse, ErrorData> {
		let Some(case_id) = request.uri.strip_prefix("plumb://cases/") else {
			return Err(ErrorData::resource_not_found(
				format!("unknown resource {}", request.uri),
				None,
			));
		};
		let loaded = self
			.library
			.case(case_id)
			.map_err(|e| ErrorData::resource_not_found(failed(&e), None))?;
		let text = serde_json::to_string_pretty(&loaded.case)
			.map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
		Ok(ReadResourceResult::new(vec![
			ResourceContents::text(text, request.uri).with_mime_type("application/json"),
		])
		.into())
	}
}

/// Serves until the client disconnects.
///
/// # Errors
///
/// When the transport fails.
pub async fn serve(library: Library, api: Option<String>) -> anyhow::Result<()> {
	let service = PlumbServer::new(library, api)
		.serve(rmcp::transport::stdio())
		.await?;
	service.waiting().await?;
	Ok(())
}
