//! NexusPM ZIP export containers. Parsing never deploys files or changes a project.

use std::{
	collections::{BTreeMap, BTreeSet},
	fs::{self, File, OpenOptions},
	io::{Cursor, Read, Seek, Write},
	path::{Path, PathBuf},
};

use nexuspm_config::Config;
use nexuspm_error::{Error, Result};
use zip::{write::FileOptions, CompressionMethod, ZipArchive, ZipWriter};

pub const CONFIG_NAME: &str = "NexusPM.toml";
pub const LOCK_NAME: &str = "NexusPM.lock";

/// Limits apply to the complete container, including configuration and lock data.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
	pub max_archive_bytes: u64,
	pub max_entries: usize,
	pub max_file_bytes: u64,
	pub max_total_bytes: u64,
}

impl Default for Limits {
	fn default() -> Self {
		Self {
			max_archive_bytes: 512 * 1024 * 1024,
			max_entries: 10_000,
			max_file_bytes: 256 * 1024 * 1024,
			max_total_bytes: 512 * 1024 * 1024,
		}
	}
}

/// Validated, owned pack. All entries are read and CRC checked before success.
/// File maps exclude the root manifest and lockfile. No automatic extraction occurs.
#[derive(Clone, Debug)]
pub struct Pack {
	config: Config,
	manifest: String,
	lock: Option<String>,
	files: BTreeMap<String, Vec<u8>>,
	limits: Limits,
}

impl Pack {
	pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
		Self::open_with_limits(path, Limits::default())
	}

	pub fn open_with_limits<P: AsRef<Path>>(path: P, limits: Limits) -> Result<Self> {
		let file: File = File::open(path)?;
		Self::from_reader(file, limits)
	}

	/// Accepts the Vec<u8> returned by nexuspm-network without a temporary ZIP.
	pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
		Self::from_reader(Cursor::new(bytes), Limits::default())
	}

	pub fn from_bytes_with_limits(bytes: Vec<u8>, limits: Limits) -> Result<Self> {
		Self::from_reader(Cursor::new(bytes), limits)
	}

	pub fn from_reader<R: Read + Seek>(mut reader: R, limits: Limits) -> Result<Self> {
		validate_limits(limits)?;
		let length: u64 = reader.seek(std::io::SeekFrom::End(0))?;
		if length > limits.max_archive_bytes {
			return Err(invalid("ZIP exceeds archive size limit"));
		}
		preflight_zip(&mut reader, length, limits)?;
		reader.seek(std::io::SeekFrom::Start(0))?;
		let mut archive: ZipArchive<R> = ZipArchive::new(reader).map_err(zip_error)?;
		if archive.len() > limits.max_entries {
			return Err(invalid("too many ZIP entries"));
		}
		let mut names: BTreeMap<String, bool> = BTreeMap::new();
		let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
		let mut total: u64 = 0;
		for index in 0..archive.len() {
			let mut entry: zip::read::ZipFile<'_> = archive.by_index(index).map_err(zip_error)?;
			let raw_name: &str = std::str::from_utf8(entry.name_raw())
				.map_err(|_| invalid("entry names must be UTF-8"))?;
			let directory: bool = entry.is_dir();
			let name: String = if directory {
				raw_name.strip_suffix('/').ok_or_else(|| invalid("invalid directory entry"))?.to_owned()
			} else {
				raw_name.to_owned()
			};
			validate_path(&name)?;
			register_path(&mut names, &name, directory)?;
			if let Some(mode) = entry.unix_mode() {
				let kind: u32 = mode & 0o170000;
				if kind != 0 && kind != if directory { 0o040000 } else { 0o100000 } {
					return Err(invalid("links and special ZIP entries are forbidden"));
				}
			}
			if directory && entry.size() != 0 {
				return Err(invalid("directory entry contains data"));
			}
			let declared: u64 = entry.size();
			if declared > limits.max_file_bytes || declared > limits.max_total_bytes.saturating_sub(total) {
				return Err(invalid("ZIP uncompressed size exceeds limits"));
			}
			let bytes: Vec<u8> = read_bounded(&mut entry, declared)?;
			if bytes.len() as u64 != declared {
				return Err(invalid("ZIP entry size mismatch"));
			}
			total += declared;
			if !directory {
				entries.insert(name, bytes);
			}
		}
		let manifest: String = decode_text(entries.remove(CONFIG_NAME)
			.ok_or_else(|| invalid("missing root NexusPM.toml"))?)?;
		let lock: Option<String> = entries.remove(LOCK_NAME).map(decode_text).transpose()?;
		Self::from_parts(manifest, lock, entries, limits)
	}

	/// Build a pack from UTF-8 manifest, optional opaque lock text and archive-relative files.
	/// Original text is retained, including comments and fields unknown to Config.
	pub fn from_parts(manifest: String, lock: Option<String>, files: BTreeMap<String, Vec<u8>>, limits: Limits) -> Result<Self> {
		validate_limits(limits)?;
		if files.len().saturating_add(1 + usize::from(lock.is_some())) > limits.max_entries {
			return Err(invalid("too many pack entries"));
		}
		let mut names: BTreeMap<String, bool> = BTreeMap::new();
		register_path(&mut names, CONFIG_NAME, false)?;
		// Reserve lock name even when no lock is supplied.
		register_path(&mut names, LOCK_NAME, false)?;
		let mut total: u64 = 0;
		add_size(&mut total, manifest.len() as u64, limits)?;
		if let Some(text) = &lock {
			add_size(&mut total, text.len() as u64, limits)?;
		}
		for (name, bytes) in &files {
			validate_path(name)?;
			register_path(&mut names, name, false)?;
			add_size(&mut total, bytes.len() as u64, limits)?;
		}
		let config: Config = Config::new(manifest.clone())?;
		if config.schema_version != 1 {
			return Err(invalid("unsupported manifest schemaVersion"));
		}
		let mut destinations: BTreeMap<String, bool> = BTreeMap::new();
		// Installation must not replace the project's manifest or lockfile with a file entry.
		register_path(&mut destinations, CONFIG_NAME, false)?;
		register_path(&mut destinations, LOCK_NAME, false)?;
		let mut referenced: BTreeSet<String> = BTreeSet::new();
		for file in config.files.values() {
			let source: &str = file.source.path();
			validate_path(source)?;
			validate_path(&file.destination)?;
			register_path(&mut destinations, &file.destination, false)?;
			let dependency: Option<&str> = file.source.dependency();
			if let Some(dependency) = dependency {
				if !config.dependencies.contains_key(dependency) {
					return Err(invalid(&format!("unknown source dependency: {}", dependency)));
				}
			} else {
				if !files.contains_key(source) {
					return Err(invalid(&format!("missing declared source: {}", source)));
				}
				referenced.insert(source.to_owned());
			}
		}
		if files.keys().any(|name: &String| !referenced.contains(name)) {
			return Err(invalid("pack contains undeclared payload files"));
		}
		Ok(Self { config, manifest, lock, files, limits })
	}

	/// Collect only declared local sources; dependency sources remain manifest-only.
	/// Never recursively bundle the cwd. Local links/reparse points and directories are rejected.
	pub fn from_project<P: AsRef<Path>>(root: P, limits: Limits) -> Result<Self> {
		validate_limits(limits)?;
		let root: PathBuf = fs::canonicalize(root)?;
		let manifest: String = decode_text(read_project_file(&root, CONFIG_NAME, limits.max_file_bytes)?)?;
		let config: Config = Config::new(manifest.clone())?;
		let lock: Option<String> = match fs::symlink_metadata(root.join(LOCK_NAME)) {
			Ok(_) => Some(decode_text(read_project_file(&root, LOCK_NAME, limits.max_file_bytes)?)?),
			Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
			Err(error) => return Err(error.into()),
		};
		let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
		let mut total: u64 = 0;
		add_size(&mut total, manifest.len() as u64, limits)?;
		if let Some(text) = &lock {
			add_size(&mut total, text.len() as u64, limits)?;
		}
		for file in config.files.values() {
			if file.source.dependency().is_some() {
				continue;
			}
			let source: &str = file.source.path();
			validate_path(source)?;
			if !files.contains_key(source) {
				if files.len().saturating_add(2 + usize::from(lock.is_some())) > limits.max_entries {
					return Err(invalid("too many pack entries"));
				}
				let limit: u64 = limits.max_file_bytes.min(limits.max_total_bytes.saturating_sub(total));
				let bytes: Vec<u8> = read_project_file(&root, source, limit)?;
				add_size(&mut total, bytes.len() as u64, limits)?;
				files.insert(source.to_owned(), bytes);
			}
		}
		Self::from_parts(manifest, lock, files, limits)
	}

	pub fn config(&self) -> &Config { &self.config }
	pub fn manifest(&self) -> &str { &self.manifest }
	pub fn lock(&self) -> Option<&str> { self.lock.as_deref() }
	pub fn files(&self) -> &BTreeMap<String, Vec<u8>> { &self.files }

	pub fn read_file(&self, source: &str) -> Result<&[u8]> {
		self.files.get(source).map(Vec::as_slice).ok_or_else(|| invalid("pack file not found"))
	}

	/// ZIP output is bounded too. Fixed timestamps and sorted payload names make repeat
	/// exports deterministic for identical text, bytes and compression-library versions.
	pub fn to_bytes(&self) -> Result<Vec<u8>> {
		let output: BoundedOutput = BoundedOutput { cursor: Cursor::new(Vec::new()), limit: self.limits.max_archive_bytes };
		let mut writer: ZipWriter<BoundedOutput> = ZipWriter::new(output);
		let options: FileOptions = FileOptions::default()
			.compression_method(CompressionMethod::Deflated)
			.last_modified_time(zip::DateTime::default())
			.unix_permissions(0o644);
		writer.start_file(CONFIG_NAME, options).map_err(zip_error)?;
		writer.write_all(self.manifest.as_bytes())?;
		if let Some(lock) = &self.lock {
			writer.start_file(LOCK_NAME, options).map_err(zip_error)?;
			writer.write_all(lock.as_bytes())?;
		}
		for (name, bytes) in &self.files {
			writer.start_file(name, options).map_err(zip_error)?;
			writer.write_all(bytes)?;
		}
		let output: BoundedOutput = writer.finish().map_err(zip_error)?;
		Ok(output.cursor.into_inner())
	}

	/// Refuses overwriting an existing output. On I/O failure a partial new file may
	/// remain; callers should use their own staging/transaction policy when required.
	pub fn save<P: AsRef<Path>>(&self, path: P) -> Result<()> {
		let bytes: Vec<u8> = self.to_bytes()?;
		let mut file: File = OpenOptions::new().write(true).create_new(true).open(path)?;
		file.write_all(&bytes)?;
		file.sync_all()?;
		Ok(())
	}
}

struct BoundedOutput {
	cursor: Cursor<Vec<u8>>,
	limit: u64,
}

impl Write for BoundedOutput {
	fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
		if bytes.len() as u64 > self.limit.saturating_sub(self.cursor.position()) {
			return Err(std::io::Error::other("ZIP output exceeds archive size limit"));
		}
		self.cursor.write(bytes)
	}

	fn flush(&mut self) -> std::io::Result<()> { self.cursor.flush() }
}

impl Seek for BoundedOutput {
	fn seek(&mut self, position: std::io::SeekFrom) -> std::io::Result<u64> {
		self.cursor.seek(position)
	}
}

/// zip 0.6 preallocates from EOCD counts before parsing entries. Bound those
/// counts first. This format deliberately excludes ZIP64 and split archives.
fn preflight_zip<R: Read + Seek>(reader: &mut R, length: u64, limits: Limits) -> Result<()> {
	let tail_size: u64 = length.min(65_557);
	reader.seek(std::io::SeekFrom::Start(length - tail_size))?;
	let mut tail: Vec<u8> = vec![0; tail_size as usize];
	reader.read_exact(&mut tail)?;
	let positions: Vec<usize> = tail.windows(4).enumerate()
		.filter_map(|(index, bytes): (usize, &[u8])| (bytes == b"PK\x05\x06").then_some(index)).collect();
	if positions.len() != 1 {
		return Err(invalid("missing or ambiguous ZIP end record"));
	}
	let offset: usize = positions[0];
	if tail.len() - offset < 22 {
		return Err(invalid("truncated ZIP end record"));
	}
	let record: &[u8] = &tail[offset..];
	let disk: u16 = u16::from_le_bytes([record[4], record[5]]);
	let directory_disk: u16 = u16::from_le_bytes([record[6], record[7]]);
	let local_count: u16 = u16::from_le_bytes([record[8], record[9]]);
	let count: u16 = u16::from_le_bytes([record[10], record[11]]);
	let size: u32 = u32::from_le_bytes([record[12], record[13], record[14], record[15]]);
	let start: u32 = u32::from_le_bytes([record[16], record[17], record[18], record[19]]);
	let comment: u16 = u16::from_le_bytes([record[20], record[21]]);
	if disk != 0 || directory_disk != 0 || local_count != count || count == u16::MAX
		|| size == u32::MAX || start == u32::MAX
		|| (offset >= 20 && &tail[offset - 20..offset - 16] == b"PK\x06\x07") {
		return Err(invalid("ZIP64 and split archives are unsupported"));
	}
	if record.len() != 22 + comment as usize || count as usize > limits.max_entries
		|| u64::from(start) + u64::from(size) != length - tail_size + offset as u64
		|| u64::from(count) * 46 > u64::from(size) {
		return Err(invalid("invalid or excessive ZIP central directory"));
	}
	Ok(())
}

fn invalid(message: &str) -> Error { Error::Pack { message: message.to_owned() } }

fn zip_error(error: zip::result::ZipError) -> Error {
	invalid(&format!("ZIP error: {}", error))
}

fn decode_text(bytes: Vec<u8>) -> Result<String> {
	String::from_utf8(bytes).map_err(|_| invalid("manifest and lock must be UTF-8"))
}

fn validate_limits(limits: Limits) -> Result<()> {
	if limits.max_archive_bytes > u32::MAX as u64 || limits.max_entries >= u16::MAX as usize
		|| limits.max_file_bytes >= u32::MAX as u64
		|| limits.max_archive_bytes == 0 || limits.max_entries == 0 || limits.max_file_bytes == 0
		|| limits.max_total_bytes == 0 || limits.max_file_bytes >= usize::MAX as u64 {
		return Err(invalid("limits must be positive and file size must fit memory"));
	}
	Ok(())
}

fn add_size(total: &mut u64, size: u64, limits: Limits) -> Result<()> {
	if size > limits.max_file_bytes || size > limits.max_total_bytes.saturating_sub(*total) {
		return Err(invalid("pack uncompressed size exceeds limits"));
	}
	*total += size;
	Ok(())
}

fn read_bounded<R: Read>(reader: &mut R, limit: u64) -> Result<Vec<u8>> {
	let mut bytes: Vec<u8> = Vec::new();
	reader.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
	if bytes.len() as u64 > limit {
		return Err(invalid("entry exceeds size limit"));
	}
	Ok(bytes)
}

/// Portable, unambiguous paths only. Reject Windows device names even on Unix.
fn validate_path(path: &str) -> Result<()> {
	if path.is_empty() || path.len() > 4096 || path.contains('\\') {
		return Err(invalid("expected a nonempty portable relative path"));
	}
	for segment in path.split('/') {
		if segment.is_empty() || segment == "." || segment == ".." || segment.len() > 255
			|| segment.ends_with(['.', ' '])
			|| segment.chars().any(|value: char| value.is_control() || ":<>\"|?*".contains(value)) {
			return Err(invalid("unsafe or ambiguous path component"));
		}
		let stem: String = segment.split('.').next().unwrap_or_default().to_uppercase();
		if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
			|| ["COM", "LPT"].iter().any(|prefix: &&str| {
				stem.strip_prefix(prefix).is_some_and(|suffix: &str| {
					matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
				})
			}) {
			return Err(invalid("Windows device path is forbidden"));
		}
	}
	Ok(())
}

fn register_path(paths: &mut BTreeMap<String, bool>, path: &str, directory: bool) -> Result<()> {
	let key: String = path.to_lowercase();
	if paths.contains_key(&key) {
		return Err(invalid(&format!("duplicate or case-colliding path: {}", path)));
	}
	let mut parent: &str = &key;
	while let Some((prefix, _)) = parent.rsplit_once('/') {
		if paths.get(prefix) == Some(&false) {
			return Err(invalid("file/directory path conflict"));
		}
		parent = prefix;
	}
	if !directory {
		let prefix: String = format!("{}/", key);
		if paths.range(prefix.clone()..).next().is_some_and(|(name, _): (&String, &bool)| name.starts_with(&prefix)) {
			return Err(invalid("file/directory path conflict"));
		}
	}
	paths.insert(key, directory);
	Ok(())
}

fn read_project_file(root: &Path, relative: &str, limit: u64) -> Result<Vec<u8>> {
	validate_path(relative)?;
	let mut path: PathBuf = root.to_path_buf();
	for component in relative.split('/') {
		path.push(component);
		let metadata: fs::Metadata = fs::symlink_metadata(&path)?;
		if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
			return Err(invalid("project sources cannot traverse links or reparse points"));
		}
	}
	let canonical: PathBuf = fs::canonicalize(&path)?;
	if !canonical.starts_with(root) {
		return Err(invalid("project source escapes root"));
	}
	let source_metadata: fs::Metadata = fs::metadata(&canonical)?;
	if !source_metadata.is_file() || source_metadata.len() > limit {
		return Err(invalid("source is not a regular file or exceeds limit"));
	}
	let mut file: File = File::open(canonical)?;
	let metadata: fs::Metadata = file.metadata()?;
	if !metadata.is_file() || metadata.len() > limit {
		return Err(invalid("source is not a regular file or exceeds limit"));
	}
	read_bounded(&mut file, limit)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
	use std::os::windows::fs::MetadataExt;
	metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &fs::Metadata) -> bool { false }
