use super::schema;

#[derive(cynic::Scalar, Clone, Debug)]
#[cynic(graphql_type = "JSON")]
pub struct Json(pub serde_json::Value);
#[derive(cynic::Scalar, Clone, Debug)]
#[cynic(graphql_type = "UInt64")]
pub struct UInt64(pub u64);

#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "Package")]
pub struct Package {
	pub id: cynic::Id,
	pub name: String,
	pub source: String,
	pub source_project_id: String,
	pub content_type: String,
}
#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "Artifact")]
pub struct Artifact {
	pub digest: String,
	pub size: UInt64,
	pub filename: String,
	pub media_type: String,
	pub metadata: Option<Json>,
}
#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "Release")]
pub struct Release {
	pub id: cynic::Id,
	pub package_id: cynic::Id,
	pub version: String,
	pub dependencies: Json,
	pub artifacts: Vec<Artifact>,
}
#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "PageInfo")]
pub struct PageInfo {
	pub end_cursor: Option<String>,
	pub has_next_page: bool,
}
#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "PackagePage")]
pub struct PackagePage { pub nodes: Vec<Package>, pub page_info: PageInfo }
#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "ReleasePage")]
pub struct ReleasePage { pub nodes: Vec<Release>, pub page_info: PageInfo }
#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "DownloadTicket")]
pub struct DownloadTicket {
	pub url: String, pub headers: Json, pub expires_at: Option<String>, pub artifact: Artifact,
}
#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "ResolvedLoader")]
pub struct ResolvedLoader { pub minecraft_version: String, pub loader: String, pub version: String, pub stable: bool }

#[derive(cynic::InputObject, serde::Deserialize)]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "SearchInput")]
#[serde(rename_all = "camelCase")]
pub struct SearchInput {
	pub query: String, pub content_type: Option<String>, pub minecraft_version: Option<String>,
	pub loader: Option<String>, pub loader_version: Option<String>, pub first: Option<i32>, pub after: Option<String>,
}
#[derive(cynic::InputObject, serde::Deserialize)]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "ReleaseFilter")]
#[serde(rename_all = "camelCase")]
pub struct ReleaseFilter {
	pub minecraft_version: Option<String>, pub loader: Option<String>, pub loader_version: Option<String>,
	pub environment: Option<String>, pub first: Option<i32>, pub after: Option<String>,
}
#[derive(cynic::InputObject, serde::Deserialize)]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "ResolveLoaderInput")]
#[serde(rename_all = "camelCase")]
pub struct ResolveLoaderInput { pub minecraft_version: String, pub loader: String, pub version: String }
