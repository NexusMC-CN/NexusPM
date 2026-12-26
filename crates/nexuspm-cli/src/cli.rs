pub mod command;
use command::Command;

use std::ffi::OsString;
use clap::Parser;
use nexuspm_error::{Error, Result};

#[derive(Parser, Debug)]
#[command(
	name = "nexuspm",
	version,
	about = "NexusPM content package manager"
)]
pub struct Cli {
	#[command(subcommand)]
	pub command: Command,
}

impl Cli {
	pub fn new() -> Self {
		Self::parse()
	}

	pub fn from_args<
		I: IntoIterator<Item = T>,
		T: Into<OsString> + Clone
	>(args: I) -> Result<Self> {
		Self::try_parse_from(args).map_err(Error::from)
	}

	pub async fn decoding(self) -> Result<()> {
		self.command.decoding().await
	}
}
