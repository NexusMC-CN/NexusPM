use serde::{Serialize, Deserialize};

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Loader {
	#[serde(rename = "type")]
	pub loader_type: String,
	pub version: String,
}
