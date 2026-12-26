use std::{fs, path::PathBuf};
use clap::Args;
use nexuspm_error::Result;
use crate::project::{self, Plan};

#[derive(Args, Debug)]
pub struct Update {
	pub packages: Vec<String>,
	#[arg(long)]
	pub latest: bool,
	#[arg(long)]
	pub target: Option<PathBuf>,
	#[arg(long)]
	pub dry_run: bool,
}
impl Update {
	pub async fn decoding(self) -> Result<()> {
		let root: PathBuf = fs::canonicalize(self.target.unwrap_or_else(|| PathBuf::from(".")))?;
		let mut plan: Plan = Plan::new(root)?;
		let ids: Vec<String> = if self.packages.is_empty() { plan.config.dependencies.keys().cloned().collect() } else { self.packages };
		for id in &ids {
			if !plan.config.dependencies.contains_key(id) { return Err(project::error(&format!("Unknown dependency: {}", id))); }
		}
		let mut refreshed: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
		for id in ids {
			if self.latest { plan.config.dependencies.get_mut(&id).ok_or_else(|| project::error("Unknown dependency"))?.version = "latest".to_owned(); }
			plan.install_dependency(&id, false, true).await?;
			refreshed.insert(id);
		}
		loop {
			let remaining: Vec<String> = plan.config.dependencies.keys().filter(|id: &&String| !refreshed.contains(*id)).cloned().collect();
			if remaining.is_empty() { break; }
			if refreshed.len() + remaining.len() > 1000 { return Err(project::error("Dependency import exceeds limit")); }
			for id in remaining { plan.install_dependency(&id, false, false).await?; refreshed.insert(id); }
		}
		plan.copy_files()?;
		plan.commit(self.dry_run, false)
	}
}
