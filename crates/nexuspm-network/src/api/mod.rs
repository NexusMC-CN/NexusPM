//! One module per API; operations are built from Rust structs, not query strings.
pub mod search;
pub mod package;
pub mod releases;
pub mod release;
pub mod latest_release;
pub mod resolve_artifact;
pub mod resolve_loader;
mod shared;

pub(crate) mod schema {
	cynic::use_schema!("graphql/schema.graphql");
}
