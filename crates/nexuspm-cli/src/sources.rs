use std::{
	collections::BTreeMap,
	env,
	fs::{self, File, OpenOptions},
	io::{ErrorKind, Write},
	path::{Path, PathBuf},
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use nexuspm_error::{Error, Result};
use nexuspm_network::{Network, DEFAULT_REGISTRY_URL, DEFAULT_SOURCE_NAME};
use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Sources {
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub default: Option<String>,
	#[serde(default)]
	pub sources: BTreeMap<String, String>,
}

fn failure(message: &str) -> Error {
	Error::Operation { message: message.to_owned() }
}

fn path() -> Result<PathBuf> {
	let cwd: PathBuf = env::current_dir().map_err(|_| failure("Cannot determine the current directory"))?;
	crate::project::safe_path(&cwd, ".nexuspm/sources.toml")
}

pub fn load() -> Result<Sources> {
	let path: PathBuf = path()?;
	let text: String = match fs::read_to_string(&path) {
		Ok(text) => text,
		Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Sources::default()),
		Err(_) => return Err(failure("Cannot read .nexuspm/sources.toml")),
	};
	let sources: Sources = basic_toml::from_str(&text)
		.map_err(|_| failure("Invalid .nexuspm/sources.toml; expected default and a [sources] table of names to URLs"))?;
	if sources.default.as_ref().is_some_and(|name: &String| !sources.sources.contains_key(name) && name != DEFAULT_SOURCE_NAME) {
		return Err(failure("The configured default source does not exist"));
	}
	Ok(sources)
}

fn save(sources: &Sources) -> Result<()> {
	let path: PathBuf = path()?;
	let directory: &Path = path.parent().ok_or_else(|| failure("Invalid sources configuration path"))?;
	fs::create_dir_all(directory).map_err(|_| failure("Cannot create .nexuspm directory"))?;
	let text: String = basic_toml::to_string(sources).map_err(|_| failure("Cannot serialize sources configuration"))?;
	let nonce: u128 = SystemTime::now().duration_since(UNIX_EPOCH)
		.map_err(|_| failure("Cannot determine timestamp for sources update"))?.as_nanos();
	let temporary: PathBuf = directory.join(format!("sources.{}.{nonce}.tmp", std::process::id()));
	let mut file: File = OpenOptions::new().write(true).create_new(true).open(&temporary)
		.map_err(|_| failure("Cannot create temporary sources configuration"))?;
	let result: Result<()> = (|| -> Result<()> {
		file.write_all(text.as_bytes()).map_err(|_| failure("Cannot write sources configuration"))?;
		file.sync_all().map_err(|_| failure("Cannot flush sources configuration"))?;
		drop(file);
		fs::rename(&temporary, &path).map_err(|_| failure("Cannot replace sources configuration"))?;
		Ok(())
	})();
	if result.is_err() {
		let _: std::io::Result<()> = fs::remove_file(&temporary);
	}
	result
}

pub fn add(name: &str, endpoint: &str) -> Result<()> {
	if name.trim().is_empty() || name.trim() != name || name.chars().any(|character: char| character.is_control()) {
		return Err(failure("Source name must be nonempty and must not contain surrounding whitespace or control characters"));
	}
	let _: Network = Network::new(endpoint, None, Duration::from_secs(30), 256 * 1024 * 1024)?;
	let mut sources: Sources = load()?;
	if sources.sources.contains_key(name) {
		return Err(failure("Source already exists; remove it before adding a different URL"));
	}
	sources.sources.insert(name.to_owned(), endpoint.to_owned());
	if sources.default.is_none() {
		sources.default = Some(name.to_owned());
	}
	save(&sources)
}

pub fn remove(name: &str) -> Result<()> {
	let mut sources: Sources = load()?;
	if sources.sources.remove(name).is_none() {
		return Err(failure("Source does not exist"));
	}
	if sources.default.as_deref() == Some(name) {
		sources.default = None;
	}
	save(&sources)
}

pub fn set_default(name: &str) -> Result<()> {
	let mut sources: Sources = load()?;
	if !sources.sources.contains_key(name) && name != DEFAULT_SOURCE_NAME {
		return Err(failure("Source does not exist"));
	}
	sources.default = Some(name.to_owned());
	save(&sources)
}

/// Return (source name, registry GraphQL endpoint). An explicit name always wins.
pub fn selected(source: Option<&str>) -> Result<(String, String)> {
	if source.is_none() || source == Some("NEXUSPM_REGISTRY") {
		match env::var("NEXUSPM_REGISTRY") {
			Ok(endpoint) if !endpoint.trim().is_empty() => return Ok(("NEXUSPM_REGISTRY".to_owned(), endpoint)),
			Ok(_) => return Err(failure("NEXUSPM_REGISTRY must not be empty")),
			Err(env::VarError::NotUnicode(_)) => return Err(failure("NEXUSPM_REGISTRY must contain valid Unicode")),
			Err(env::VarError::NotPresent) => {},
		}
	}
	let sources: Sources = load()?;
	let name: &str = source.or(sources.default.as_deref()).unwrap_or(DEFAULT_SOURCE_NAME);
	if let Some(endpoint) = sources.sources.get(name) {
		return Ok((name.to_owned(), endpoint.clone()));
	}
	if name == DEFAULT_SOURCE_NAME {
		return Ok((DEFAULT_SOURCE_NAME.to_owned(), DEFAULT_REGISTRY_URL.to_owned()));
	}
	Err(failure("Requested source does not exist; use source list to inspect configured sources"))
}

/// Tokens are used in memory only; the environment supplies the default token.
pub fn network(source: Option<&str>, token: Option<&str>) -> Result<Network> {
	let selection: (String, String) = selected(source)?;
	let token: Option<String> = match token {
		Some(token) => Some(token.to_owned()),
		None => match env::var("NEXUSPM_TOKEN") {
			Ok(token) => Some(token),
			Err(env::VarError::NotPresent) => None,
			Err(env::VarError::NotUnicode(_)) => return Err(failure("NEXUSPM_TOKEN must contain valid Unicode")),
		},
	};
	Network::new(&selection.1, token, Duration::from_secs(30), 256 * 1024 * 1024)
}
