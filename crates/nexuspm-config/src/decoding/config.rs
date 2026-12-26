mod package;
mod minecraft;
mod dependencies;
mod file;
pub use package::Package;
pub use minecraft::Minecraft;
pub use dependencies::Dependencies;
pub use file::{File, FileSource};

use nexuspm_error::Error;
use std::{
	collections::BTreeMap,
	fmt::{self, Formatter},
};
use serde::{
	de::{Error as DeError, IgnoredAny, MapAccess, Visitor},
	Deserialize, Deserializer, Serialize, Serializer,
};

#[derive(Serialize, Clone, Debug)]
pub struct Config {
	#[serde(rename = "schemaVersion")]
	pub schema_version: u8,
	pub package: Package,
	pub minecraft: Minecraft,
	#[serde(serialize_with = "serialize_entries", skip_serializing_if = "BTreeMap::is_empty")]
	pub dependencies: BTreeMap<String, Dependencies>,
	#[serde(serialize_with = "serialize_entries", skip_serializing_if = "BTreeMap::is_empty")]
	pub files: BTreeMap<String, File>,
}

impl Config {
	pub fn new(content: String) -> nexuspm_error::Result<Self> {
		basic_toml::from_str(&content).map_err(Error::from)
	}
}

impl<'de> Deserialize<'de> for Config {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: Deserializer<'de>,
	{
		deserializer.deserialize_map(ConfigVisitor)
	}
}

struct ConfigVisitor;

impl<'de> Visitor<'de> for ConfigVisitor {
	type Value = Config;

	fn expecting(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
		formatter.write_str("a NexusPM configuration table")
	}

	fn visit_map<M>(self, mut map: M) -> Result<Config, M::Error>
	where
		M: MapAccess<'de>,
	{
		let mut schema_version: Option<u8> = None;
		let mut package: Option<Package> = None;
		let mut minecraft: Option<Minecraft> = None;
		let mut dependencies: Option<BTreeMap<String, Dependencies>> = None;
		let mut files: Option<BTreeMap<String, File>> = None;

		while let Some(key) = map.next_key::<String>()? {
			match key.as_str() {
				"schemaVersion" => {
					if schema_version.is_some() {
						return Err(M::Error::duplicate_field("schemaVersion"));
					}
					schema_version = Some(map.next_value()?);
				},
				"package" => {
					if package.is_some() {
						return Err(M::Error::duplicate_field("package"));
					}
					package = Some(map.next_value()?);
				},
				"minecraft" => {
					if minecraft.is_some() {
						return Err(M::Error::duplicate_field("minecraft"));
					}
					minecraft = Some(map.next_value()?);
				},
				"dependencies" => {
					if dependencies.is_some() {
						return Err(M::Error::duplicate_field("dependencies"));
					}
					let entries: Vec<Dependencies> = map.next_value()?;
					dependencies = Some(index_entries(entries, "dependencies", |entry: &Dependencies| -> &str {
						&entry.id
					})?);
				},
				"files" => {
					if files.is_some() {
						return Err(M::Error::duplicate_field("files"));
					}
					let entries: Vec<File> = map.next_value()?;
					files = Some(index_entries(entries, "files", |entry: &File| -> &str {
						&entry.id
					})?);
				},
				_ => {
					map.next_value::<IgnoredAny>()?;
				},
			}
		}

		Ok(Config {
			schema_version: schema_version.ok_or_else(|| M::Error::missing_field("schemaVersion"))?,
			package: package.ok_or_else(|| M::Error::missing_field("package"))?,
			minecraft: minecraft.ok_or_else(|| M::Error::missing_field("minecraft"))?,
			dependencies: dependencies.unwrap_or_default(),
			files: files.unwrap_or_default(),
		})
	}
}

fn index_entries<T, E, F>(entries: Vec<T>, collection: &'static str, id_of: F) -> Result<BTreeMap<String, T>, E>
where
	E: DeError,
	F: Fn(&T) -> &str,
{
	let mut indexed: BTreeMap<String, T> = BTreeMap::new();
	for entry in entries {
		let id: String = id_of(&entry).to_owned();
		if indexed.insert(id.clone(), entry).is_some() {
			return Err(E::custom(Error::DuplicateConfigId { collection, id }));
		}
	}
	Ok(indexed)
}

// 保持输出为 [[files]] 和 [[dependencies]]，避免序列化成以 id 命名的表。
fn serialize_entries<
	S: Serializer,
	T: Serialize
	>(entries: &BTreeMap<String, T>, serializer: S) -> Result<S::Ok, S::Error> {
	let values: Vec<&T> = entries.values().collect();
	values.serialize(serializer)
}
