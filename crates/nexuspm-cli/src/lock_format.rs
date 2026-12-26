//! TOML disk representation, independent from Registry JSON wire types.
//! Opaque JSON fields are encoded as JSON text to preserve null/heterogeneous data.
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use nexuspm_error::Result;
use crate::project::{error, Lock};

pub fn encode(lock: &Lock) -> Result<Vec<u8>> {
	let mut value: Value = serde_json::to_value(lock).map_err(|_| error("Cannot encode lock model"))?;
	transform(&mut value, true)?;
	let data: LockData = serde_json::from_value(value).map_err(|_| error("Cannot encode lock disk fields"))?;
	let disk: DiskLock = DiskLock {
		format: "nexuspm-lock-toml-v1".to_owned(), schema_version: data.schema_version,
		manifest_sha256: data.manifest_sha256, dependencies: data.dependencies, files: data.files,
	};
	let text: String = toml::to_string_pretty(&disk)
		.map_err(|cause: toml::ser::Error| error(&format!("Cannot serialize TOML lock: {}", cause)))?;
	let restored: Lock = decode(&text)?;
	if serde_json::to_value(&restored).ok() != serde_json::to_value(lock).ok() {
		return Err(error("TOML lock round-trip changed data; refusing to write"));
	}
	Ok(text.into_bytes())
}

pub fn decode(text: &str) -> Result<Lock> {
	// Transitional read support only. Frozen/ci never rewrite the original bytes.
	if text.trim_start().starts_with('{') {
		return serde_json::from_str(text).map_err(|_| error("Invalid legacy JSON lockfile"));
	}
	let disk: DiskLock = toml::from_str(text).map_err(|cause: toml::de::Error| error(&format!("Invalid TOML lock: {}", cause)))?;
	if disk.format != "nexuspm-lock-toml-v1" { return Err(error("Unsupported lock format")); }
	let mut value: Value = serde_json::to_value(LockData {
		schema_version: disk.schema_version, manifest_sha256: disk.manifest_sha256,
		dependencies: disk.dependencies, files: disk.files,
	}).map_err(|_| error("Cannot decode lock disk fields"))?;
	transform(&mut value, false)?;
	serde_json::from_value(value).map_err(|_| error("Invalid TOML lock model"))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DiskLock {
	format: String,
	schema_version: u32,
	manifest_sha256: String,
	dependencies: BTreeMap<String, Value>,
	files: BTreeMap<String, Value>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LockData {
	schema_version: u32,
	manifest_sha256: String,
	dependencies: BTreeMap<String, Value>,
	files: BTreeMap<String, Value>,
}

fn transform(value: &mut Value, encode: bool) -> Result<()> {
	let root: &mut serde_json::Map<String, Value> = value.as_object_mut().ok_or_else(|| error("Invalid lock root"))?;
	if let Some(entries) = root.get_mut("dependencies").and_then(Value::as_object_mut) {
		for entry in entries.values_mut() {
			let release: &mut serde_json::Map<String, Value> = entry.get_mut("release").and_then(Value::as_object_mut).ok_or_else(|| error("Invalid locked release"))?;
			json_field(release, "dependencies", encode)?;
			if let Some(artifacts) = release.get_mut("artifacts").and_then(Value::as_array_mut) {
				for artifact in artifacts { artifact_fields(artifact, encode)?; }
			}
		}
	}
	if let Some(entries) = root.get_mut("files").and_then(Value::as_object_mut) {
		for entry in entries.values_mut() {
			let object: &mut serde_json::Map<String, Value> = entry.as_object_mut().ok_or_else(|| error("Invalid managed file"))?;
			if encode && object.get("artifact").is_some_and(Value::is_null) { object.remove("artifact"); }
			if let Some(artifact) = object.get_mut("artifact") { artifact_fields(artifact, encode)?; }
		}
	}
	Ok(())
}

fn artifact_fields(artifact: &mut Value, encode: bool) -> Result<()> {
	let object: &mut serde_json::Map<String, Value> = artifact.as_object_mut().ok_or_else(|| error("Invalid locked artifact"))?;
	json_field(object, "metadata", encode)
}

fn json_field(object: &mut serde_json::Map<String, Value>, name: &str, encode: bool) -> Result<()> {
	let encoded_name: String = format!("{}_json", name);
	if encode {
		let value: Value = object.remove(name).ok_or_else(|| error("Missing opaque lock field"))?;
		let text: String = serde_json::to_string(&value).map_err(|_| error("Cannot encode opaque lock metadata"))?;
		object.insert(encoded_name, Value::String(text));
	} else {
		let text: Value = object.remove(&encoded_name).ok_or_else(|| error("Missing JSON-encoded lock field"))?;
		let decoded: Value = serde_json::from_str(text.as_str().ok_or_else(|| error("Expected JSON string in lock metadata"))?).map_err(|_| error("Invalid JSON-encoded lock metadata"))?;
		object.insert(name.to_owned(), decoded);
	}
	Ok(())
}
