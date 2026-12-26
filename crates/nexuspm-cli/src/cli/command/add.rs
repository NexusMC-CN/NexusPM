use clap::Args;
use nexuspm_error::Result;
use super::Install;
use crate::project;

#[derive(Args, Debug)]
pub struct Add {
	pub package: String,
	#[arg(long)]
	pub version: Option<String>,
	#[arg(long)]
	pub source: Option<String>,
	#[arg(long = "type")]
	pub package_type: Option<String>,
	#[arg(long)]
	pub optional: bool,
}
impl Add {
	pub async fn decoding(self) -> Result<()> {
		if self.optional || self.package_type.is_some() { return Err(project::error("Optional dependencies/type override are not supported; content type comes from Registry")); }
		Install { packages: vec![self.package], target: None, frozen: false, force: false, dry_run: false, source: self.source, version: self.version }.decoding().await
	}
}
