use std::{fs, path::{Path, PathBuf}};
use clap::Args;
use nexuspm_config::Dependencies;
use nexuspm_error::Result;
use nexuspm_network::{Network, Package};
use nexuspm_pack::LOCK_NAME;
use crate::{project::{self, Plan}, sources};

#[derive(Args, Debug)]
pub struct Install {
	/// Package names/IDs, local ZIP paths or export ZIP URLs
	pub packages: Vec<String>,
	/// Project directory (defaults to cwd)
	#[arg(long, alias = "dir")]
	pub target: Option<PathBuf>,
	#[arg(long, alias = "frozen-lockfile")]
	pub frozen: bool,
	/// Overwrite conflicting payload files; safety and ownership checks still apply
	#[arg(long)]
	pub force: bool,
	#[arg(long)]
	pub dry_run: bool,
	#[arg(long)]
	pub source: Option<String>,
	#[arg(long)]
	pub version: Option<String>,
}

impl Install {
	pub async fn decoding(self) -> Result<()> {
		if self.frozen && (!self.packages.is_empty() || self.version.is_some()) { return Err(project::error("Frozen install does not accept new packages or versions")); }
		let root: PathBuf = fs::canonicalize(self.target.unwrap_or_else(|| PathBuf::from(".")))?;
		let mut plan: Plan = Plan::new(root.clone())?;
		plan.force = self.force;
		plan.locked_only = self.frozen;
		let frozen_snapshot: project::Lock = plan.lock.clone();
		let frozen_config: String = project::config_text(&plan.config)?;
		if self.frozen {
			crate::lock_validation::validate(&plan.config, &plan.lock)?;
			if !root.join(LOCK_NAME).is_file() || plan.lock.manifest_sha256 != project::hash(project::config_text(&plan.config)?.as_bytes()) { return Err(project::error("Frozen lockfile is missing or does not match configuration")); }
		}
		for input in &self.packages {
			if Path::new(input).try_exists()? {
				let location: String = fs::canonicalize(input)?.to_str().ok_or_else(|| project::error("Local package path must be UTF-8"))?.to_owned();
				let bytes: Vec<u8> = project::read_archive(&location).await?;
				if nexuspm_pack::Pack::from_bytes(bytes.clone()).is_ok() {
					plan.import_archive(bytes, &location, false, false)?;
				} else { plan.import_local_mod(bytes, &location, false, false, None).await?; }
			} else if input.starts_with("http://") || input.starts_with("https://") {
				plan.import_archive(project::read_archive(input).await?, input, false, false)?;
			} else {
				let previous: Option<Dependencies> = plan.config.dependencies.get(input).cloned();
				let selected: Option<&str> = self.source.as_deref().or(previous.as_ref().map(|item: &Dependencies| item.source.as_str()));
				let (source, _): (String, String) = sources::selected(selected)?;
				let network: Network = sources::network(selected, None)?;
				let package: Package = project::lookup(&network, input).await?;
				let dependency: Dependencies = Dependencies { id: package.id.clone(), dependency_type: package.content_type, source, version: self.version.clone().unwrap_or_else(|| "latest".to_owned()), environment: vec!["client".to_owned(), "server".to_owned()] };
				if let Some(existing) = plan.config.dependencies.get_mut(&package.id) {
					if existing.source != dependency.source || existing.dependency_type != dependency.dependency_type { return Err(project::error("Dependency source/type conflict; use remove before switching source")); }
					// Omitted version means lock-first; latest is used only without a lock.
					existing.version = self.version.clone().unwrap_or_else(|| "latest".to_owned());
				} else { plan.config.dependencies.insert(package.id, dependency); }
			}
		}
		let mut installed: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
		loop {
			let ids: Vec<String> = plan.config.dependencies.keys().filter(|id: &&String| !installed.contains(*id)).cloned().collect();
			if ids.is_empty() { break; }
			if installed.len() + ids.len() > 1000 { return Err(project::error("Dependency import exceeds limit")); }
			for id in ids { plan.install_dependency(&id, self.frozen, false).await?; installed.insert(id); }
		}
		plan.copy_files()?;
		if self.frozen && (serde_json::to_value(&plan.lock).ok() != serde_json::to_value(&frozen_snapshot).ok() || project::config_text(&plan.config)? != frozen_config) {
			return Err(project::error("Frozen install would change locked files or dependency metadata"));
		}
		plan.commit(self.dry_run, self.frozen)
	}
}
