use serde::{Serialize, Deserialize};

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Dependencies {
	pub id: String,
	#[serde(rename = "type")]
	pub dependency_type: String,
	pub source: String,
	pub version: String,
	pub environment: Vec<String>,
}
