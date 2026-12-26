use super::{schema, shared};
use cynic::QueryBuilder;

#[derive(cynic::QueryVariables, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variables { pub digest: String }

#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "Query", variables = "Variables")]
pub struct Response {
	#[arguments(digest: $digest)]
	pub resolve_artifact: shared::DownloadTicket,
}

pub fn build(variables: Variables) -> cynic::Operation<Response, Variables> {
	Response::build(variables)
}
