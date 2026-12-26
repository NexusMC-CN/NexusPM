use std::{collections::{BTreeMap, BTreeSet}, env, fs, io::{self, IsTerminal}, path::{Path, PathBuf}};
use clap::Args;
use dialoguer::{Confirm, MultiSelect, theme::ColorfulTheme};
use nexuspm_config::{Config, File, FileSource};
use nexuspm_error::Result;
use nexuspm_pack::{Limits, Pack as Archive};
use crate::project::{self, Lock, Plan};

#[derive(Args, Debug)]
pub struct Pack {
	/// Output ZIP path (defaults to package name-version.zip)
	#[arg(long, short)]
	pub output: Option<PathBuf>,
	/// Inspect candidate files without opening the TUI or writing an archive
	#[arg(long)]
	pub dry_run: bool,
}

impl Pack {
	pub async fn decoding(self) -> Result<()> {
		let root: PathBuf = env::current_dir()?;
		// Hold the project operation guard until archiving finishes.
		let plan: Plan = Plan::new(root.clone())?;
		let base: Archive = Archive::from_project(&root, Limits::default())?;
		let mut config: Config = base.config().clone();
		let lock: &Lock = &plan.lock;
		if !config.dependencies.is_empty() {
			crate::lock_validation::validate(&config, lock)?;
			if lock.manifest_sha256 != project::hash(project::config_text(&config)?.as_bytes()) {
				return Err(project::error("Configuration/lock mismatch; run install before pack"));
			}
		}
		// Do not silently lose modifications to files represented by dependencies.
		for entry in lock.files.values() {
			let path: PathBuf = project::safe_path(&root, &entry.path)?;
			let bytes: Vec<u8> = read_regular(&path)?;
			if project::hash(&bytes) != entry.sha256 {
				return Err(project::error(&format!("Managed file modified: {}. Restore it with ci or explicitly change its source before packing", entry.path)));
			}
		}
		let mut known: BTreeSet<String> = BTreeSet::new();
		for file in config.files.values() {
			known.insert(file.destination.to_lowercase());
			if file.source.dependency().is_none() { known.insert(file.source.path().to_lowercase()); }
		}
		for entry in lock.files.values() { known.insert(entry.path.to_lowercase()); }
		let mut candidates: Vec<String> = Vec::new();
		for directory in ["mods", "config"] { scan(&root, directory, &known, &mut candidates)?; }
		candidates.sort();
		println!("Dependencies: {}; undeclared mods/config files: {}", config.dependencies.len(), candidates.len());
		if self.dry_run {
			for path in &candidates { println!("[ ] {}", path); }
			println!("Dry run: no files changed");
			return Ok(());
		}
		let selected: Vec<usize> = if candidates.is_empty() { Vec::new() } else {
			if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
				return Err(project::error("Undeclared files require an interactive terminal; use pack --dry-run to list candidates"));
			}
			let theme: ColorfulTheme = ColorfulTheme::default();
			let choices: Vec<usize> = MultiSelect::with_theme(&theme)
				.with_prompt("Include undeclared files? Up/Down: move; Space: select; Enter: continue; Esc: cancel")
				.items(&candidates).max_length(18).interact_opt()
				.map_err(|cause| project::error(&format!("Archive selection failed: {}", cause)))?
				.ok_or_else(|| project::error("Archive cancelled"))?;
			if !Confirm::with_theme(&theme).with_prompt(format!("Create archive with {} additional files?", choices.len()))
				.default(false).interact().map_err(|cause| project::error(&format!("Archive confirmation failed: {}", cause)))? {
				return Err(project::error("Archive cancelled"));
			}
			choices
		};
		let mut payload: BTreeMap<String, Vec<u8>> = base.files().clone();
		let mut total: usize = payload.values().map(Vec::len).sum();
		for index in selected {
			let path: &String = &candidates[index];
			let bytes: Vec<u8> = read_regular(&project::safe_path(&root, path)?)?;
			total = total.checked_add(bytes.len()).ok_or_else(|| project::error("Archive size overflow"))?;
			if total > 512 * 1024 * 1024 { return Err(project::error("Archive payload exceeds 512 MiB")); }
			let mut id: String = format!("local:{}", path);
			while config.files.contains_key(&id) { id.push('_'); }
			config.files.insert(id.clone(), File {
				id, source: FileSource::Local(path.clone()), destination: path.clone(),
				file_type: if path.starts_with("mods/") { "mod" } else { "config" }.to_owned(),
				environment: vec!["client".to_owned(), "server".to_owned()], action: "copy".to_owned(),
			});
			payload.insert(path.clone(), bytes);
		}
		// Freeze dependency versions in the exported manifest without editing the project.
		for (id, dependency) in &mut config.dependencies {
			let entry: &project::LockedDependency = lock.dependencies.get(id).ok_or_else(|| project::error("Missing locked dependency"))?;
			dependency.version = entry.release.version.clone();
		}
		let manifest: String = project::config_text(&config)?;
		// Archive has a derived manifest: do not embed a stale project lock.
		// Imports resolve dependencies using their own trusted sources.
		let archive: Archive = Archive::from_parts(manifest, None, payload, Limits::default())?;
		let filename: String = format!("{}-{}.zip", config.package.name, config.package.version);
		let safe_name: String = filename.chars().map(|character: char| if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') { character } else { '_' }).collect();
		let output: PathBuf = self.output.unwrap_or_else(|| root.join(safe_name));
		archive.save(&output)?;
		println!("Created {} ({} local files; {} dependencies)", output.display(), archive.files().len(), config.dependencies.len());
		Ok(())
	}
}

fn read_regular(path: &Path) -> Result<Vec<u8>> {
	let metadata: fs::Metadata = fs::symlink_metadata(path)?;
	if unsafe_entry(&metadata) || !metadata.is_file() || metadata.len() > 256 * 1024 * 1024 {
		return Err(project::error(&format!("Not a safe regular file or exceeds 256 MiB: {}", path.display())));
	}
	Ok(fs::read(path)?)
}

fn scan(root: &Path, relative: &str, known: &BTreeSet<String>, candidates: &mut Vec<String>) -> Result<()> {
	if relative.split('/').count() > 64 { return Err(project::error("Archive scan exceeds 64 directory levels")); }
	let path: PathBuf = project::safe_path(root, relative)?;
	let metadata: fs::Metadata = match fs::symlink_metadata(&path) {
		Ok(metadata) => metadata,
		Err(cause) if cause.kind() == io::ErrorKind::NotFound => return Ok(()),
		Err(cause) => return Err(cause.into()),
	};
	if unsafe_entry(&metadata) { return Err(project::error(&format!("Links/reparse points cannot be packed: {}", relative))); }
	if metadata.is_dir() {
		for entry in fs::read_dir(path)? {
			let entry: fs::DirEntry = entry?;
			let name: String = entry.file_name().into_string().map_err(|_| project::error("Non-UTF8 archive filename"))?;
			scan(root, &format!("{}/{}", relative, name), known, candidates)?;
		}
	} else if metadata.is_file() {
		if !known.contains(&relative.to_lowercase()) { candidates.push(relative.to_owned()); }
		if candidates.len() > 9998 { return Err(project::error("Too many undeclared files")); }
	} else { return Err(project::error("Unsupported filesystem entry")); }
	Ok(())
}

fn unsafe_entry(metadata: &fs::Metadata) -> bool {
	if metadata.file_type().is_symlink() { return true; }
	#[cfg(windows)]
	{
		use std::os::windows::fs::MetadataExt;
		return metadata.file_attributes() & 0x400 != 0;
	}
	#[cfg(not(windows))]
	false
}
