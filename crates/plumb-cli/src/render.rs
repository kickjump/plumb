//! Hands a scene to the reenactment renderer, and defines how video models may restyle it.

use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use plumb_core::model::RenderJob;
use plumb_core::model::SceneSpec;
use plumb_core::model::Stylise;

/// Environment variable naming the renderer script (`render/render.ts` by default).
pub const RENDERER_ENV: &str = "PLUMB_RENDERER";

/// Restyles a finished render. Implementations may change the look of every frame; they must
/// never add, remove or move people, actions or objects, and they must keep the watermark.
pub trait Stylizer {
	/// Provider id as written in [`Stylise::provider`].
	fn provider(&self) -> &str;

	/// Writes a restyled copy of `input` to `output`.
	///
	/// # Errors
	///
	/// When the provider fails.
	fn stylise(&self, input: &Path, output: &Path, request: &Stylise) -> Result<()>;
}

/// Video-model providers available in this build. None yet: restyling is an interface only, so
/// every reenactment is exactly what the simulation drew.
pub fn stylizers() -> Vec<Box<dyn Stylizer>> {
	Vec::new()
}

/// Where the renderer script lives: `$PLUMB_RENDERER`, else `render/render.ts` beside the cases.
pub fn renderer_path(cases_root: &Path) -> PathBuf {
	std::env::var_os(RENDERER_ENV).map_or_else(
		|| {
			cases_root
				.parent()
				.unwrap_or(cases_root)
				.join("render")
				.join("render.ts")
		},
		PathBuf::from,
	)
}

/// Renders `scene` to `output` with the Node renderer, then restyles it if asked.
///
/// # Errors
///
/// When the renderer is missing or fails, or the requested provider is not available.
pub fn render(
	cases_root: &Path,
	scene: SceneSpec,
	output: &Path,
	stylise: Option<Stylise>,
) -> Result<PathBuf> {
	let stylizer = match &stylise {
		Some(request) => Some(
			stylizers()
				.into_iter()
				.find(|s| s.provider() == request.provider)
				.with_context(|| {
					format!(
						"no video-model provider {:?} in this build; restyling is an interface only. Render without --style.",
						request.provider
					)
				})?,
		),
		None => None,
	};
	let renderer = renderer_path(cases_root);
	if !renderer.is_file() {
		bail!(
			"renderer not found at {}. Set {RENDERER_ENV}, or use `plumb scene` to get the SceneSpec for another renderer.",
			renderer.display()
		);
	}
	let output = std::path::absolute(output)?;
	let job = RenderJob {
		scene,
		output: output.display().to_string(),
		stylise: stylise.clone(),
	};
	let job_path = std::env::temp_dir().join(format!("plumb-render-{}.json", std::process::id()));
	std::fs::write(&job_path, serde_json::to_vec_pretty(&job)?)?;
	let status = Command::new("node")
		.arg(&renderer)
		.arg(&job_path)
		.status()
		.context("cannot start node to run the renderer")?;
	let _ = std::fs::remove_file(&job_path);
	if !status.success() {
		bail!("the renderer failed ({status})");
	}
	if let (Some(stylizer), Some(request)) = (stylizer, stylise) {
		let styled = output.with_extension("styled.mp4");
		stylizer.stylise(&output, &styled, &request)?;
		return Ok(styled);
	}
	Ok(output)
}
