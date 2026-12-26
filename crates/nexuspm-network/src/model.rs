use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The inspector's complete Report is carried in `metadata`, without field projection.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
	pub id: String,
	pub name: String,
	pub source: String,
	pub source_project_id: String,
	pub content_type: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchInput {
	pub query: String,
	pub content_type: Option<String>,
	pub minecraft_version: Option<String>,
	pub loader: Option<String>,
	pub loader_version: Option<String>,
	pub first: Option<u32>,
	pub after: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseFilter {
	pub minecraft_version: Option<String>,
	pub loader: Option<String>,
	pub loader_version: Option<String>,
	pub environment: Option<String>,
	pub first: Option<u32>,
	pub after: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
	pub nodes: Vec<T>,
	pub page_info: PageInfo,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageInfo {
	pub end_cursor: Option<String>,
	pub has_next_page: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
	pub id: String,
	pub package_id: String,
	pub version: String,
	pub dependencies: Value,
	pub artifacts: Vec<Artifact>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
	pub digest: String,
	pub size: u64,
	pub filename: String,
	pub media_type: String,
	/// Full nexusmeta-inspect Report, or null for content not inspected yet.
	pub metadata: Value,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTicket {
	pub url: String,
	pub headers: BTreeMap<String, String>,
	pub expires_at: Option<String>,
	pub artifact: Artifact,
}

