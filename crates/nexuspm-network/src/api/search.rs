use super::{schema, shared};
use cynic::QueryBuilder;

#[derive(cynic::QueryVariables, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variables { pub input: shared::SearchInput }

#[derive(cynic::QueryFragment, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cynic(schema_path = "graphql/schema.graphql", graphql_type = "Query", variables = "Variables")]
pub struct Response {
	#[arguments(input: $input)]
	pub search: shared::PackagePage,
}

pub fn build(variables: Variables) -> cynic::Operation<Response, Variables> {
	Response::build(variables)
}
