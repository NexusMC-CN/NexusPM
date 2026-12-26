use super::{schema, shared};
use cynic::QueryBuilder;

#[derive(cynic::QueryVariables, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variables { pub package_id: cynic::Id, pub filter: shared::ReleaseFilter }

#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "Query", variables = "Variables")]
pub struct Response {
	#[arguments(packageId: $package_id, filter: $filter)]
	pub latest_release: Option<shared::Release>,
}

pub fn build(variables: Variables) -> cynic::Operation<Response, Variables> {
	Response::build(variables)
}
