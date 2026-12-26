mod loader;
pub use loader::Loader;

use serde::{Serialize, Deserialize};

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Minecraft {
	pub version: String,
	pub loader: Loader,
}
