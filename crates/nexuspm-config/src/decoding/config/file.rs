use serde::{Serialize, Deserialize};

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(untagged)]
pub enum FileSource {
	Local(String),
	Dependency { dependency: String, path: String },
}
impl FileSource {
	pub fn path(&self) -> &str {
		match self { Self::Local(path) | Self::Dependency { path, .. } => path }
	}
	pub fn dependency(&self) -> Option<&str> {
		match self { Self::Local(_) => None, Self::Dependency { dependency, .. } => Some(dependency) }
	}
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct File {
	pub id: String,
	pub destination: String,
	#[serde(rename = "type")]
	pub file_type: String,
	pub environment: Vec<String>,
	pub action: String,
	// Table-valued dependency source must be emitted after scalar fields in TOML.
	pub source: FileSource,
}
