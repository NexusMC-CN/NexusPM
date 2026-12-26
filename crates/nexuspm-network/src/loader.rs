//! Loader version resolution through the selected Registry, scoped to Minecraft.
use serde::{Deserialize, Serialize};
use serde_json::json;
use nexuspm_error::Result;
use crate::{failure, Network};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveLoaderInput {
	pub minecraft_version: String,
	pub loader: String,
	/// Concrete version, `latest`, or `@latest`.
	pub version: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedLoader {
	pub minecraft_version: String,
	pub loader: String,
	pub version: String,
	pub stable: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Resolution { resolve_loader: Option<ResolvedLoader> }

impl Network {
	/// Null means unavailable for this Minecraft/loader pair. No fallback to an
	/// unverified input and no lexical sorting of vendor version strings.
	pub async fn resolve_loader(&self, input: &ResolveLoaderInput) -> Result<ResolvedLoader> {
		if !matches!(input.loader.as_str(), "fabric" | "forge" | "neoforge" | "quilt" | "vanilla") {
			return Err(failure("resolveLoader", "unsupported loader type"));
		}
		if input.minecraft_version.trim().is_empty() || !concrete(&input.minecraft_version) {
			return Err(failure("resolveLoader", "expected concrete Minecraft version"));
		}
		let latest: bool = matches!(input.version.as_str(), "latest" | "@latest");
		if !latest && !concrete(&input.version) { return Err(failure("resolveLoader", "invalid loader version")); }
		let data: Resolution = self.operation(json!({ "input": input }), crate::api::resolve_loader::build).await?;
		let resolved: ResolvedLoader = data.resolve_loader.ok_or_else(|| failure("resolveLoader", "loader version is unavailable for selected Minecraft version"))?;
		if resolved.minecraft_version != input.minecraft_version || resolved.loader != input.loader
			|| !concrete(&resolved.version) || (!latest && resolved.version != input.version) || (latest && !resolved.stable) {
			return Err(failure("resolveLoader", "Registry returned mismatched or non-concrete loader version"));
		}
		Ok(resolved)
	}
}

fn concrete(version: &str) -> bool {
	!version.is_empty() && !matches!(version, "latest" | "@latest" | "*")
		&& !version.chars().any(|value: char| value.is_whitespace() || value.is_control() || matches!(value, '@' | '*' | '/' | '\\'))
}
