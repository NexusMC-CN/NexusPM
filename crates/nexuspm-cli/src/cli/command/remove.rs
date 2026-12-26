use std::{env, path::PathBuf};
use clap::Args;
use nexuspm_error::Result;
use crate::project::{self, Plan};

#[derive(Args, Debug)]
pub struct Remove {
	/// Package ID; with --all this is a content type
	pub package: String,
	#[arg(long)]
	pub all: bool,
}
impl Remove {
	pub async fn decoding(self) -> Result<()> {
		let root: PathBuf = env::current_dir()?;
		let mut plan: Plan = Plan::new(root)?;
		let ids: Vec<String> = if self.all {
			plan.config.dependencies.values().filter(|entry: &&nexuspm_config::Dependencies| entry.dependency_type == self.package).map(|entry: &nexuspm_config::Dependencies| entry.id.clone()).collect()
		} else { vec![self.package] };
		if ids.is_empty() { return Err(project::error("No dependencies matched")); }
		for id in &ids { if !plan.config.dependencies.contains_key(id) { return Err(project::error("Unknown dependency")); } }
		for id in ids { plan.remove_owner(&id)?; }
		plan.commit(false, false)
	}
}
