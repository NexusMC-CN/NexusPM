use serde::{Serialize, Deserialize};

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Package {
	pub id: String,
	pub name: String,
	pub version: String,
}
