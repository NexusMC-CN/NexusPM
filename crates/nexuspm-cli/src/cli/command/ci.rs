use std::path::PathBuf;
use clap::Args;
use nexuspm_error::Result;
use super::Install;

/// Reinstall exactly the locked managed file set without modifying configuration.
#[derive(Args, Debug)]
pub struct Ci {
	#[arg(long, alias = "dir")]
	pub target: Option<PathBuf>,
	#[arg(long)]
	pub dry_run: bool,
}
impl Ci {
	pub async fn decoding(self) -> Result<()> {
		Install {
			packages: Vec::new(), target: self.target, frozen: true,
			force: true, dry_run: self.dry_run, source: None, version: None,
		}.decoding().await
	}
}
