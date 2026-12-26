//! CLI application services. All downloads and conflict checks finish before commit.
use std::{collections::{BTreeMap, BTreeSet}, fs::{self, File, OpenOptions}, io::Write, path::{Path, PathBuf}};

use nexuspm_config::{Config, Dependencies};
use nexuspm_error::{Error, Result};
use nexuspm_network::{Artifact, Network, Package, Release, ReleaseFilter, SearchInput};
use nexuspm_pack::{Pack, CONFIG_NAME, LOCK_NAME};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::sources;

pub fn error(message: &str) -> Error { Error::Operation { message: message.to_owned() } }
pub fn hash(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Managed {
	pub path: String,
	pub sha256: String,
	pub owner: String,
	pub artifact: Option<Artifact>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LockedDependency {
	pub source: String,
	pub endpoint: String,
	pub release: Release,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Lock {
	pub schema_version: u32,
	pub manifest_sha256: String,
	pub dependencies: BTreeMap<String, LockedDependency>,
	pub files: BTreeMap<String, Managed>,
}

pub fn config_text(config: &Config) -> Result<String> {
	basic_toml::to_string(config).map_err(|value| error(&format!("Cannot serialize configuration: {}", value)))
}

pub fn load(root: &Path) -> Result<Config> {
	let path: PathBuf = safe_path(root, CONFIG_NAME)?;
	let text: String = nexuspm_fs::read(&path).map_err(|cause: Error| {
		if matches!(&cause, Error::FileOperation { source, .. } if source.kind() == std::io::ErrorKind::NotFound) {
			error(&format!("Missing project configuration '{}'; run `nexuspm init` in this directory before installing", path.display()))
		} else { cause }
	})?;
	let config: Config = Config::new(text)?;
	if config.schema_version != 1 { return Err(error("Unsupported schemaVersion")); }
	Ok(config)
}

pub fn load_lock(root: &Path) -> Result<Lock> {
	let path: PathBuf = safe_path(root, LOCK_NAME)?;
	if !path.exists() { return Ok(Lock::default()); }
	let lock: Lock = crate::lock_format::decode(&nexuspm_fs::read(path)?)?;
	if lock.schema_version != 1 { return Err(error("Unsupported lock schema")); }
	for (path, file) in &lock.files {
		if path != &file.path { return Err(error("Lock path/key mismatch")); }
		let lower: String = path.to_lowercase();
		if lower.starts_with(".git/") || lower == ".git" { return Err(error("Payload cannot manage Git metadata")); }
		if lower == CONFIG_NAME.to_lowercase() || lower == LOCK_NAME.to_lowercase() || lower == ".nexuspm" || lower.starts_with(".nexuspm/") {
			return Err(error("Lock payload cannot manage project metadata"));
		}
		if file.sha256.len() != 64 || !file.sha256.bytes().all(|byte: u8| byte.is_ascii_hexdigit()) { return Err(error("Invalid managed SHA-256")); }
		safe_path(root, path)?;
	}
	Ok(lock)
}

pub fn safe_path(root: &Path, relative: &str) -> Result<PathBuf> {
	if relative.is_empty() || relative.contains('\\') { return Err(error("Unsafe relative path")); }
	let mut path: PathBuf = root.to_path_buf();
	for segment in relative.split('/') {
		if segment.is_empty() || segment == "." || segment == ".." || segment.ends_with(['.', ' '])
			|| segment.chars().any(|value: char| value.is_control() || ":<>\"|?*".contains(value)) {
			return Err(error("Unsafe relative path"));
		}
		let stem: String = segment.split('.').next().unwrap_or_default().to_uppercase();
		if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
			|| ["COM", "LPT"].iter().any(|prefix: &&str| stem.strip_prefix(prefix).is_some_and(|suffix: &str| matches!(suffix, "1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³"))) {
			return Err(error("Device path forbidden"));
		}
		path.push(segment);
		match fs::symlink_metadata(&path) {
			Ok(metadata) => {
				if metadata.file_type().is_symlink() || reparse(&metadata) { return Err(error("Links/reparse points are not allowed in managed paths")); }
			},
			Err(value) if value.kind() == std::io::ErrorKind::NotFound => {},
			Err(value) => return Err(value.into()),
		}
	}
	Ok(path)
}

#[cfg(windows)]
fn reparse(metadata: &fs::Metadata) -> bool {
	use std::os::windows::fs::MetadataExt;
	metadata.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn reparse(_metadata: &fs::Metadata) -> bool { false }

struct ProjectGuard { path: PathBuf }
impl Drop for ProjectGuard {
	fn drop(&mut self) { let _: std::io::Result<()> = fs::remove_file(&self.path); }
}

pub struct Plan {
	pub force: bool,
	pub locked_only: bool,
	_guard: ProjectGuard,
	archives: BTreeMap<String, Pack>,
	pub root: PathBuf,
	pub config: Config,
	pub lock: Lock,
	writes: BTreeMap<String, Vec<u8>>,
	deletes: BTreeSet<String>,
	originals: BTreeMap<String, Option<Vec<u8>>>,
}

impl Plan {
	pub fn new(root: PathBuf) -> Result<Self> {
		let directory: PathBuf = safe_path(&root, ".nexuspm")?;
		fs::create_dir_all(directory)?;
		let guard_path: PathBuf = safe_path(&root, ".nexuspm/install.guard")?;
		let mut guard_file: File = OpenOptions::new().write(true).create_new(true).open(&guard_path)
			.map_err(|_| error("Another operation is running, or stale .nexuspm/install.guard exists; remove only after confirming no NexusPM process is active"))?;
		let guard: ProjectGuard = ProjectGuard { path: guard_path };
		writeln!(guard_file, "{}", std::process::id())?;
		let mut originals: BTreeMap<String, Option<Vec<u8>>> = BTreeMap::new();
		for name in [CONFIG_NAME, LOCK_NAME] {
			let path: PathBuf = safe_path(&root, name)?;
			originals.insert(name.to_owned(), if path.exists() { Some(fs::read(path)?) } else { None });
		}
		let config: Config = load(&root)?;
		let lock: Lock = load_lock(&root)?;
		// Configuration is closed for CLI edits: refuse unknown fields rather than
		// silently dropping them when serializing the typed model.
		let original: String = nexuspm_fs::read(safe_path(&root, CONFIG_NAME)?)?;
		let raw: serde_json::Value = basic_toml::from_str(&original).map_err(Error::from)?;
		let mut normalized: serde_json::Value = basic_toml::from_str(&config_text(&config)?).map_err(Error::from)?;
		let mut raw: serde_json::Value = raw;
		for value in [&mut raw, &mut normalized] {
			if let Some(object) = value.as_object_mut() {
				object.entry("dependencies").or_insert_with(|| serde_json::json!([]));
				object.entry("files").or_insert_with(|| serde_json::json!([]));
			}
		}
		if raw != normalized { return Err(error("Configuration contains unknown/noncanonical fields; CLI refuses to discard them")); }
		Ok(Self { force: false, locked_only: false, _guard: guard, archives: BTreeMap::new(), root, config, lock, writes: BTreeMap::new(), deletes: BTreeSet::new(), originals })
	}

	fn current(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
		if let Some(bytes) = self.originals.get(path) { return Ok(bytes.clone()); }
		let target: PathBuf = safe_path(&self.root, path)?;
		let bytes: Option<Vec<u8>> = match fs::metadata(&target) {
			Ok(metadata) => {
				if !metadata.is_file() || metadata.len() > 512 * 1024 * 1024 { return Err(error("Target is not a regular file or exceeds 512 MiB")); }
				Some(fs::read(target)?)
			},
			Err(value) if value.kind() == std::io::ErrorKind::NotFound => None,
			Err(value) => return Err(value.into()),
		};
		self.originals.insert(path.to_owned(), bytes.clone());
		Ok(bytes)
	}

	fn stage(&mut self, path: &str, bytes: Vec<u8>, allow_managed: bool) -> Result<()> {
		let lower: String = path.to_lowercase();
		if lower.starts_with(".git/") || lower == ".git" { return Err(error("Payload cannot manage Git metadata")); }
		if lower == CONFIG_NAME.to_lowercase() || lower == LOCK_NAME.to_lowercase()
			|| lower.starts_with(&(CONFIG_NAME.to_lowercase() + "/")) || lower.starts_with(&(LOCK_NAME.to_lowercase() + "/"))
			|| lower == ".nexuspm" || lower.starts_with(".nexuspm/") {
			return Err(error("Payload cannot replace project metadata"));
		}
		safe_path(&self.root, path)?;
		for existing in self.writes.keys().chain(self.lock.files.keys()) {
			let other: String = existing.to_lowercase();
			if (other == lower && existing != path) || other.starts_with(&(lower.clone() + "/")) || lower.starts_with(&(other + "/")) {
				return Err(error(&format!("Path conflict: {} / {}", path, existing)));
			}
		}
		if let Some(previous) = self.writes.get(path) {
			if previous != &bytes { return Err(error(&format!("Conflicting writes: {}", path))); }
			return Ok(());
		}
		if let Some(current) = self.current(path)? {
			if current != bytes {
				let managed: bool = allow_managed && self.lock.files.get(path).is_some_and(|entry: &Managed| entry.sha256 == hash(&current));
				if !managed && !(self.force && (!self.locked_only || self.lock.files.contains_key(path))) { return Err(error(&format!("Conflict: existing file differs: {}", path))); }
			}
		}
		self.writes.insert(path.to_owned(), bytes);
		Ok(())
	}

	fn managed(&mut self, path: &str, bytes: Vec<u8>, owner: &str, artifact: Option<Artifact>) -> Result<()> {
		if path.eq_ignore_ascii_case(CONFIG_NAME) || path.eq_ignore_ascii_case(LOCK_NAME) || path.to_lowercase().starts_with(".nexuspm/") {
			return Err(error("Payload cannot replace project metadata"));
		}
		if self.lock.files.get(path).is_some_and(|file: &Managed| file.owner != owner) {
			return Err(error(&format!("File already owned by another dependency: {}", path)));
		}
		let digest: String = hash(&bytes);
		if self.locked_only && !self.lock.files.get(path).is_some_and(|entry: &Managed| entry.owner == owner && entry.sha256 == digest) {
			return Err(error("Frozen deployment differs from locked file identity or digest"));
		}
		let artifact: Option<Artifact> = if self.locked_only { self.lock.files.get(path).and_then(|entry: &Managed| entry.artifact.clone()) } else { artifact };
		self.stage(path, bytes, true)?;
		self.lock.files.insert(path.to_owned(), Managed { path: path.to_owned(), sha256: digest, owner: owner.to_owned(), artifact });
		Ok(())
	}

	pub fn remove_owner(&mut self, owner: &str) -> Result<()> {
		let definitions: BTreeSet<String> = self.config.files.values()
			.filter(|file: &&nexuspm_config::File| file.source.dependency() == Some(owner))
			.map(|file: &nexuspm_config::File| file.id.clone()).collect();
		// Ownership comes from explicit dependency sources, not directory guesses.
		let paths: Vec<String> = self.lock.files.values().filter(|file: &&Managed| {
			file.owner == owner || file.owner.strip_prefix("file:").is_some_and(|id: &str| definitions.contains(id))
		}).map(|file: &Managed| file.path.clone()).collect();
		for path in paths {
			if let Some(bytes) = self.current(&path)? {
				if hash(&bytes) != self.lock.files[&path].sha256 { return Err(error(&format!("Conflict: modified managed file {}", path))); }
				self.deletes.insert(path.clone());
			}
			self.lock.files.remove(&path);
		}
		for id in definitions { self.config.files.remove(&id); }
		self.config.dependencies.remove(owner);
		self.lock.dependencies.remove(owner);
		Ok(())
	}

	pub async fn import_local_mod(&mut self, bytes: Vec<u8>, location: &str, frozen: bool, refresh: bool, expected_id: Option<&str>) -> Result<()> {
		let filename: String = Path::new(location).file_name().and_then(|name: &std::ffi::OsStr| name.to_str()).ok_or_else(|| error("Invalid local Mod filename"))?.to_owned();
		let metadata: serde_json::Value = crate::inspect::inspect(filename.clone(), bytes.clone()).await?;
		if !matches!(metadata.get("status").and_then(serde_json::Value::as_str), Some("complete" | "partial")) { return Err(error("Local file is not recognized as valid Minecraft content")); }
		let components: &Vec<serde_json::Value> = metadata.get("components").and_then(serde_json::Value::as_array).ok_or_else(|| error("Missing Mod components"))?;
		let component: &serde_json::Value = components.iter().find(|item: &&serde_json::Value| item.get("kind").and_then(serde_json::Value::as_str) == Some("mod") && item.get("game_id").and_then(serde_json::Value::as_str) == Some("minecraft"))
			.ok_or_else(|| error("Local archive has no recognized Minecraft Mod"))?;
		let loader: &str = component.get("loader").and_then(serde_json::Value::as_str).ok_or_else(|| error("Missing Mod loader"))?;
		if loader != self.config.minecraft.loader.loader_type { return Err(error("Local Mod loader differs from project loader")); }
		let mod_id: &str = component.get("id").and_then(serde_json::Value::as_str).filter(|value: &&str| !value.is_empty()).ok_or_else(|| error("Local Mod has no ID"))?;
		let version: String = component.get("version").and_then(serde_json::Value::as_str).filter(|value: &&str| !value.is_empty()).ok_or_else(|| error("Local Mod has no version"))?.to_owned();
		let id: String = format!("local:{}:{}", loader, mod_id);
		if expected_id.is_some_and(|expected: &str| expected != id) { return Err(error("Local Mod identity changed")); }
		let digest: String = hash(&bytes);
		let artifact: Artifact = Artifact { digest: digest.clone(), size: bytes.len() as u64, filename: filename.clone(), media_type: "application/java-archive".to_owned(), metadata };
		if let Some(existing) = self.config.dependencies.get(&id) {
			if existing.source != location || existing.dependency_type != "mod" || (!refresh && !matches!(existing.version.as_str(), "latest" | "@latest" | "*") && existing.version != version) { return Err(error("Local Mod dependency conflict")); }
		} else if frozen { return Err(error("Frozen install requires declared local Mod")); }
		if let Some(entry) = self.lock.dependencies.get(&id) {
			if !refresh && (entry.source != location || entry.release.version != version || entry.release.artifacts.len() != 1 || entry.release.artifacts[0].digest != digest) { return Err(error("Local Mod changed since locking; use update after review")); }
		} else if frozen { return Err(error("Frozen install requires locked local Mod")); }
		let path: String = format!("mods/{}", filename);
		let old_paths: Vec<String> = self.lock.files.values().filter(|file: &&Managed| file.owner == id && file.path != path).map(|file: &Managed| file.path.clone()).collect();
		self.managed(&path, bytes, &id, Some(artifact.clone()))?;
		for obsolete in old_paths {
			if let Some(current) = self.current(&obsolete)? {
				if hash(&current) != self.lock.files[&obsolete].sha256 { return Err(error("Cannot remove modified obsolete local Mod")); }
				self.deletes.insert(obsolete.clone());
			}
			self.lock.files.remove(&obsolete);
		}
		if !frozen {
			self.config.dependencies.insert(id.clone(), Dependencies { id: id.clone(), dependency_type: "mod".to_owned(), source: location.to_owned(), version: version.clone(), environment: vec!["client".to_owned(), "server".to_owned()] });
			self.lock.dependencies.insert(id.clone(), LockedDependency { source: location.to_owned(), endpoint: location.to_owned(), release: Release { id: format!("{}@{}", id, version), package_id: id, version, dependencies: serde_json::json!([]), artifacts: vec![artifact] } });
		}
		Ok(())
	}

	pub fn import_archive(&mut self, bytes: Vec<u8>, location: &str, frozen: bool, refresh: bool) -> Result<()> {
		let digest: String = hash(&bytes);
		let size: u64 = bytes.len() as u64;
		let pack: Pack = Pack::from_bytes(bytes)?;
		let id: String = pack.config().package.id.clone();
		if id.is_empty() || id.starts_with("file:") || pack.config().dependencies.contains_key(&id) { return Err(error("Invalid or self-referencing archive package ID")); }
		let version: String = pack.config().package.version.clone();
		if let Some(entry) = self.lock.dependencies.get(&id) {
			if frozen && (entry.source != location || entry.endpoint != location || entry.release.version != version || entry.release.package_id != id) {
				return Err(error("Frozen archive identity/source differs from lock"));
			}
			if !refresh && !entry.release.artifacts.iter().any(|artifact: &Artifact| artifact.digest == digest && artifact.size == size) {
				return Err(error("Dependency archive changed since locking; use update after review"));
			}
		} else if frozen { return Err(error("Frozen install requires archive lock entry")); }
		let dependency: Dependencies = Dependencies { id: id.clone(), dependency_type: "modpack".to_owned(), source: location.to_owned(), version: version.clone(), environment: vec!["client".to_owned(), "server".to_owned()] };
		if let Some(existing) = self.config.dependencies.get(&id) {
			if existing.source != location || existing.dependency_type != "modpack" || (!refresh && !matches!(existing.version.as_str(), "latest" | "@latest" | "*") && existing.version != version) { return Err(error("Imported archive dependency conflicts with existing dependency")); }
		}
		if !frozen { self.config.dependencies.insert(id.clone(), dependency); }
		let artifact: Artifact = Artifact { digest, size, filename: "package.zip".to_owned(), media_type: "application/zip".to_owned(), metadata: serde_json::Value::Null };
		if !frozen {
			self.lock.dependencies.insert(id.clone(), LockedDependency {
				source: location.to_owned(), endpoint: location.to_owned(),
				release: Release { id: format!("{}@{}", id, version), package_id: id.clone(), version, dependencies: serde_json::json!([]), artifacts: vec![artifact] },
			});
		}
		self.merge_pack(&pack, &id)
	}

	pub fn merge_pack(&mut self, pack: &Pack, owner: &str) -> Result<()> {
		let incoming: &Config = pack.config();
		if incoming.minecraft.version != self.config.minecraft.version || incoming.minecraft.loader.loader_type != self.config.minecraft.loader.loader_type || incoming.minecraft.loader.version != self.config.minecraft.loader.version {
			return Err(error("Conflict: imported Minecraft/loader configuration differs"));
		}
		for (id, dependency) in &incoming.dependencies {
			if let Some(existing) = self.config.dependencies.get(id) {
				if serde_json::to_value(existing).ok() != serde_json::to_value(dependency).ok() {
					if !self.force || self.locked_only { return Err(error(&format!("Dependency conflict: {}", id))); }
					self.config.dependencies.insert(id.clone(), dependency.clone());
				}
			} else {
				if self.locked_only { return Err(error("Frozen archive introduces undeclared dependency")); }
				self.config.dependencies.insert(id.clone(), dependency.clone());
			}
		}
		for (id, file) in &incoming.files {
			if file.action != "copy" { return Err(error("Only files.action=copy is currently supported")); }
			let mut deployed: nexuspm_config::File = file.clone();
			if file.source.dependency().is_none() {
				deployed.source = nexuspm_config::FileSource::Dependency { dependency: owner.to_owned(), path: file.source.path().to_owned() };
			}
			if let Some(existing) = self.config.files.get(id) {
				if serde_json::to_value(existing).ok() != serde_json::to_value(&deployed).ok() {
					if !self.force || self.locked_only { return Err(error(&format!("File definition conflict: {}", id))); }
					if existing.destination != deployed.destination { return Err(error("--force cannot relocate a managed file; remove its old declaration explicitly")); }
				}
			} else if self.locked_only { return Err(error("Frozen archive introduces undeclared file")); }
			for (other_id, other) in &self.config.files {
				if other_id != id && other.destination.eq_ignore_ascii_case(&file.destination) { return Err(error("File destination conflict")); }
			}
			if file.source.dependency().is_none() {
				let bytes: Vec<u8> = pack.read_file(file.source.path())?.to_vec();
				self.stage(&file.destination, bytes.clone(), false)?;
				self.managed(&file.destination, bytes, &format!("file:{}", id), None)?;
			}
			self.config.files.insert(id.clone(), deployed);
		}
		self.archives.insert(owner.to_owned(), pack.clone());
		Ok(())
	}

	pub fn copy_files(&mut self) -> Result<()> {
		let files: Vec<nexuspm_config::File> = self.config.files.values().cloned().collect();
		for file in files {
			if file.action != "copy" { return Err(error("Only files.action=copy is currently supported")); }
			let bytes: Vec<u8> = if let Some(dependency) = file.source.dependency() {
				let pack: &Pack = self.archives.get(dependency).ok_or_else(|| error(&format!("Dependency archive not loaded: {}", dependency)))?;
				pack.read_file(file.source.path())?.to_vec()
			} else if let Some(staged) = self.writes.get(file.source.path()) { staged.clone() } else {
				let path: PathBuf = safe_path(&self.root, file.source.path())?;
				let metadata: fs::Metadata = fs::metadata(&path).map_err(|source: std::io::Error| Error::FileOperation {
					operation: "inspect declared source", path: path.clone(), source,
				})?;
				if !metadata.is_file() || metadata.len() > 256 * 1024 * 1024 { return Err(error("Invalid source file")); }
				fs::read(&path).map_err(|source: std::io::Error| Error::FileOperation {
					operation: "read declared source", path, source,
				})?
			};
			self.managed(&file.destination, bytes, &format!("file:{}", file.id), None)?;
		}
		Ok(())
	}

	pub async fn install_dependency(&mut self, id: &str, frozen: bool, refresh: bool) -> Result<()> {
		if id.starts_with("file:") { return Err(error("Dependency IDs starting with file: are reserved for file ownership")); }
		let dependency: Dependencies = self.config.dependencies.get(id).cloned().ok_or_else(|| error("Unknown dependency"))?;
		if dependency.dependency_type == "mod" && Path::new(&dependency.source).is_absolute() {
			let bytes: Vec<u8> = read_archive(&dependency.source).await?;
			self.import_local_mod(bytes, &dependency.source, frozen, refresh, Some(id)).await?;
			if !self.config.dependencies.contains_key(id) { return Err(error("Local Mod identity changed")); }
			return Ok(());
		}
		if dependency.dependency_type == "modpack" && is_direct(&dependency.source) {
			if self.archives.contains_key(id) { return Ok(()); }
			let bytes: Vec<u8> = read_archive(&dependency.source).await?;
			let pack: Pack = Pack::from_bytes(bytes.clone())?;
			if pack.config().package.id != id { return Err(error("Downloaded archive package ID differs from dependency")); }
			self.import_archive(bytes, &dependency.source, frozen, refresh)?;
			return Ok(());
		}
		let old_paths: Vec<String> = self.lock.files.values().filter(|file: &&Managed| file.owner == id).map(|file: &Managed| file.path.clone()).collect();
		let locked: Option<LockedDependency> = self.lock.dependencies.get(id).cloned();
		let reusable: bool = locked.as_ref().is_some_and(|entry: &LockedDependency| {
			entry.source == dependency.source && (matches!(dependency.version.as_str(), "latest" | "*") || entry.release.version == dependency.version
				|| semver::VersionReq::parse(&dependency.version).is_ok_and(|range: semver::VersionReq| semver::Version::parse(&entry.release.version).is_ok_and(|version: semver::Version| range.matches(&version))))
		});
		let resolved: LockedDependency = if !refresh && reusable {
			locked.ok_or_else(|| error("Missing lock entry"))?
		} else {
			if frozen { return Err(error("Frozen install requires every dependency to be locked")); }
			let (source, endpoint): (String, String) = sources::selected(Some(&dependency.source))?;
			let network: Network = sources::network(Some(&dependency.source), None)?;
			let release: Release = choose_release(&network, id, &dependency.version, &self.config).await?;
			LockedDependency { source, endpoint, release }
		};
		if resolved.release.package_id != id { return Err(error("Locked package ID mismatch")); }
		if resolved.release.dependencies != serde_json::json!([]) && resolved.release.dependencies != serde_json::json!({}) && !resolved.release.dependencies.is_null() {
			return Err(error("Release has transitive dependencies whose JSON schema is not standardized; refusing incomplete installation"));
		}
		let (_, trusted_endpoint): (String, String) = sources::selected(Some(&dependency.source))?;
		if resolved.endpoint != trusted_endpoint || resolved.source != dependency.source {
			return Err(error("Lock endpoint/source differs from configured trusted source; use update to re-resolve"));
		}
		let network: Network = sources::network(Some(&dependency.source), None)?;
		network.resolve_loader(&nexuspm_network::ResolveLoaderInput {
			minecraft_version: self.config.minecraft.version.clone(), loader: self.config.minecraft.loader.loader_type.clone(), version: self.config.minecraft.loader.version.clone(),
		}).await?;
		let compatible: Release = choose_release(&network, id, &resolved.release.version, &self.config).await?;
		if compatible.id != resolved.release.id { return Err(error("Locked release is incompatible with current Minecraft/Loader version")); }
		if resolved.release.artifacts.is_empty() { return Err(error("Release has no artifacts")); }
		for artifact in &resolved.release.artifacts {
			let ticket: nexuspm_network::DownloadTicket = network.resolve_artifact(&artifact.digest).await
				.map_err(|cause: Error| error(&format!("Dependency '{}' release '{}': cannot resolve locked artifact {}: {}. If the development Registry was reset, explicitly update this dependency after review", id, resolved.release.id, artifact.digest, cause)))?;
			let bytes: Vec<u8> = network.download_artifact(&ticket, artifact).await
				.map_err(|cause: Error| error(&format!("Dependency '{}': artifact {} download failed: {}", id, artifact.digest, cause)))?;
			if dependency.dependency_type == "modpack" {
				let pack: Pack = Pack::from_bytes(bytes)?;
				if pack.config().package.id != id || pack.config().package.version != resolved.release.version { return Err(error("Registry archive identity differs from Release")); }
				self.merge_pack(&pack, id)?;
			} else {
				if artifact.filename.contains('/') || artifact.filename.contains('\\') { return Err(error("Artifact filename cannot contain directories")); }
				let directory: &str = match dependency.dependency_type.as_str() {
					"mod" => "mods", "plugin" => "plugins", "resourcepack" | "resource_pack" => "resourcepacks", "shader" => "shaderpacks",
					_ => return Err(error("Unsupported content type; use explicit files for custom installation paths")),
				};
				let path: String = format!("{}/{}", directory, artifact.filename);
				let metadata: serde_json::Value = crate::inspect::inspect(artifact.filename.clone(), bytes.clone()).await?;
				if !matches!(metadata.get("status").and_then(serde_json::Value::as_str), Some("complete" | "partial")) {
					return Err(error("Downloaded artifact was not recognized as valid Minecraft content"));
				}
				let mut inspected: Artifact = artifact.clone();
				inspected.metadata = metadata;
				self.managed(&path, bytes, id, Some(inspected))?;
			}
		}
		for path in old_paths {
			if !self.writes.contains_key(&path) {
				if let Some(bytes) = self.current(&path)? {
					if hash(&bytes) != self.lock.files[&path].sha256 { return Err(error("Cannot remove modified obsolete artifact")); }
					self.deletes.insert(path.clone());
				}
				self.lock.files.remove(&path);
			}
		}
		self.lock.dependencies.insert(id.to_owned(), resolved);
		Ok(())
	}

	pub fn commit(mut self, dry_run: bool, preserve_manifest: bool) -> Result<()> {
		let manifest: String = if preserve_manifest { nexuspm_fs::read(safe_path(&self.root, CONFIG_NAME)?)? } else { config_text(&self.config)? };
		if preserve_manifest {
			// Frozen/ci never even rewrite metadata files; original snapshots are
			// still checked by apply before any payload changes are committed.
			return self.apply(dry_run);
		}
		crate::lock_validation::validate(&self.config, &self.lock)?;
		self.lock.schema_version = 1;
		self.lock.manifest_sha256 = hash(config_text(&self.config)?.as_bytes());
		let lock: Vec<u8> = crate::lock_format::encode(&self.lock)?;
		// Metadata may replace prior metadata, but is never mixed with payload paths.
		for (path, bytes) in [(CONFIG_NAME, manifest.into_bytes()), (LOCK_NAME, lock)] {
			if self.writes.contains_key(path) { return Err(error("Payload/metadata conflict")); }
			self.current(path)?;
			self.writes.insert(path.to_owned(), bytes);
		}
		self.apply(dry_run)
	}

	fn apply(mut self, dry_run: bool) -> Result<()> {
		for path in self.writes.keys() { self.deletes.remove(path); }
		println!("Plan: {} writes, {} removals", self.writes.len(), self.deletes.len());
		if dry_run { println!("Dry run: no files changed"); return Ok(()); }
		// Detect modifications since planning, before touching any managed files.
		for (path, original) in &self.originals {
			let target: PathBuf = safe_path(&self.root, path)?;
			let now: Option<Vec<u8>> = if target.exists() { Some(fs::read(target)?) } else { None };
			if &now != original { return Err(error("Project changed during planning; retry")); }
		}
		let mut applied: Vec<String> = Vec::new();
		let outcome: Result<()> = (|| -> Result<()> {
			for (path, bytes) in &self.writes {
				let target: PathBuf = safe_path(&self.root, path)?;
				if let Some(parent) = target.parent() { fs::create_dir_all(parent)?; }
				applied.push(path.clone());
				write_atomic(&target, bytes)?;
			}
			for path in &self.deletes {
				let target: PathBuf = safe_path(&self.root, path)?;
				// Absolute resolved target was checked above and against planning snapshot.
				applied.push(path.clone());
				fs::remove_file(target)?;
			}
			Ok(())
		})();
		if let Err(cause) = outcome {
			let mut rollback_failed: bool = false;
			for path in applied.iter().rev() {
				let result: Result<()> = (|| -> Result<()> {
					let target: PathBuf = safe_path(&self.root, path)?;
					if let Some(Some(bytes)) = self.originals.get(path) { write_atomic(&target, bytes) }
					else if target.exists() { fs::remove_file(&target).map_err(Error::from) } else { Ok(()) }
				})();
				if result.is_err() { rollback_failed = true; }
			}
			return Err(error(&format!("Commit failed: {}; rollback {}", cause, if rollback_failed { "incomplete; inspect project" } else { "completed" })));
		}
		println!("Done");
		Ok(())
	}
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
	let parent: &Path = path.parent().ok_or_else(|| error("Invalid target parent"))?;
	let temporary: PathBuf = parent.join(format!(".nexuspm-write-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_| error("Invalid system clock"))?.as_nanos()));
	let mut file: File = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
	let result: Result<()> = (|| -> Result<()> {
		file.write_all(bytes)?;
		file.sync_all()?;
		drop(file);
		// Both paths are absolute, built under the validated project parent.
		fs::rename(&temporary, path)?;
		Ok(())
	})();
	if result.is_err() { let _: std::io::Result<()> = fs::remove_file(&temporary); }
	result
}

pub fn is_direct(source: &str) -> bool {
	source.starts_with("http://") || source.starts_with("https://") || Path::new(source).is_absolute()
}

pub async fn read_archive(location: &str) -> Result<Vec<u8>> {
	if location.starts_with("http://") || location.starts_with("https://") {
		let network: Network = Network::new(nexuspm_network::DEFAULT_REGISTRY_URL, None, std::time::Duration::from_secs(120), 256 * 1024 * 1024)?;
		network.download_bytes(location).await
	} else {
		let path: &Path = Path::new(location);
		let metadata: fs::Metadata = fs::metadata(path)?;
		if !metadata.is_file() || metadata.len() > 256 * 1024 * 1024 { return Err(error("Invalid archive file or exceeds limit")); }
		fs::read(path).map_err(Error::from)
	}
}

pub async fn lookup(network: &Network, query: &str) -> Result<Package> {
	// Search first so a name can be accepted as well as the canonical package ID.
	let mut cursor: Option<String> = None;
	let mut found: Vec<Package> = Vec::new();
	for _ in 0..100 {
		let page: nexuspm_network::Page<Package> = network.search(&SearchInput { query: query.to_owned(), first: Some(100), after: cursor.clone(), ..Default::default() }).await?;
		for item in page.nodes {
			if item.id == query { return Ok(item); }
			found.push(item);
		}
		if !page.page_info.has_next_page { break; }
		if page.page_info.end_cursor.is_none() || page.page_info.end_cursor == cursor { return Err(error("Invalid search pagination")); }
		cursor = page.page_info.end_cursor;
	}
	if found.len() == 1 { return found.pop().ok_or_else(|| error("No result")); }
	Err(error(if found.is_empty() { "No matching package" } else { "Ambiguous package name; use exact package ID from search" }))
}

pub async fn choose_release(network: &Network, id: &str, requirement: &str, config: &Config) -> Result<Release> {
	if matches!(requirement, "latest" | "@latest" | "*") {
		return network.latest_release(id, &ReleaseFilter {
			minecraft_version: Some(config.minecraft.version.clone()), loader: Some(config.minecraft.loader.loader_type.clone()), loader_version: Some(config.minecraft.loader.version.clone()), ..Default::default()
		}).await;
	}
	let mut cursor: Option<String> = None;
	let mut candidates: Vec<Release> = Vec::new();
	let constraint: Option<semver::VersionReq> = if matches!(requirement, "latest" | "*") { None } else { semver::VersionReq::parse(requirement).ok() };
	for _ in 0..100 {
		let page: nexuspm_network::Page<Release> = network.releases(id, &ReleaseFilter { minecraft_version: Some(config.minecraft.version.clone()), loader: Some(config.minecraft.loader.loader_type.clone()), loader_version: Some(config.minecraft.loader.version.clone()), first: Some(100), after: cursor.clone(), ..Default::default() }).await?;
		for release in page.nodes {
			if release.version == requirement { return Ok(release); }
			if matches!(requirement, "latest" | "*") || constraint.as_ref().is_some_and(|range: &semver::VersionReq| semver::Version::parse(&release.version).is_ok_and(|version: semver::Version| range.matches(&version))) { candidates.push(release); }
		}
		if !page.page_info.has_next_page { break; }
		if page.page_info.end_cursor.is_none() || page.page_info.end_cursor == cursor { return Err(error("Invalid version pagination")); }
		cursor = page.page_info.end_cursor;
	}
	candidates.sort_by(|left: &Release, right: &Release| semver::Version::parse(&right.version).ok().cmp(&semver::Version::parse(&left.version).ok()));
	if candidates.len() > 1 && (semver::Version::parse(&candidates[0].version).is_err() || semver::Version::parse(&candidates[1].version).is_err()) {
		return Err(error("Cannot order non-SemVer versions; specify exact version"));
	}
	candidates.into_iter().next().ok_or_else(|| error("No compatible release matches requested version"))
}
