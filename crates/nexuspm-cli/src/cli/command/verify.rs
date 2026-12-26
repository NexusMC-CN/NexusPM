use std::{fs, path::PathBuf};
use clap::Args;
use nexuspm_error::Result;
use nexuspm_pack::LOCK_NAME;
use crate::project;

#[derive(Args, Debug)]
pub struct Verify {
	#[arg(long)]
	pub target: Option<PathBuf>,
	/// Always verifies SHA-256; retained for compatibility
	#[arg(long)]
	pub deep: bool,
	#[arg(long)]
	pub repair: bool,
}
impl Verify {
	pub async fn decoding(self) -> Result<()> {
		if self.repair { return Err(project::error("Automatic repair is not supported; restore modified files explicitly before install")); }
		let root: PathBuf = fs::canonicalize(self.target.unwrap_or_else(|| PathBuf::from(".")))?;
		if !root.join(LOCK_NAME).is_file() { return Err(project::error("No lockfile; run install first")); }
		let config: nexuspm_config::Config = project::load(&root)?;
		let lock: project::Lock = project::load_lock(&root)?;
		if lock.manifest_sha256 != project::hash(project::config_text(&config)?.as_bytes()) { return Err(project::error("Configuration changed since last install")); }
		crate::lock_validation::validate(&config, &lock)?;
		let mut failures: Vec<String> = Vec::new();
		for file in lock.files.values() {
			let path: PathBuf = project::safe_path(&root, &file.path)?;
			match fs::metadata(&path) {
				Ok(metadata) if metadata.is_file() && metadata.len() <= 512 * 1024 * 1024 => {
					if project::hash(&fs::read(path)?) != file.sha256 { failures.push(file.path.clone()); }
				},
				_ => failures.push(file.path.clone()),
			}
		}
		if !failures.is_empty() { return Err(project::error(&format!("Missing or modified files: {}", failures.join(", ")))); }
		println!("Verified {} managed files (SHA-256)", lock.files.len());
		Ok(())
	}
}
