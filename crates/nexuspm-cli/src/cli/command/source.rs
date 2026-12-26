use nexuspm_error::{Error, Result};

use crate::sources::{self, Sources};

use clap::{Args, Subcommand};

#[derive(Subcommand, Debug)]
pub enum SourceCommand {
	/// List configured repositories
	List(List),
	/// Add a repository
	Add(Add),
	/// Remove a repository
	Remove(Remove),
	/// Set the default repository
	SetDefault(SetDefault),
}
#[derive(Args, Debug)]
pub struct Source {
	#[command(subcommand)]
	pub action: SourceCommand,
}

#[derive(Args, Debug)]
pub struct Add {
	/// Repository name
	pub name: String,
	/// Repository URL
	pub url: String,
}

#[derive(Args, Debug)]
pub struct Remove {
	/// Repository name
	pub name: String,
}

#[derive(Args, Debug)]
pub struct SetDefault {
	/// Repository name
	pub name: String,
}

#[derive(Args, Debug)]
pub struct List {}

impl Source {
	pub async fn decoding(self) -> Result<()> {
		self.action.decoding().await
	}
}

impl Add {
	pub async fn decoding(self) -> Result<()> {
		sources::add(&self.name, &self.url)
	}
}

impl Remove {
	pub async fn decoding(self) -> Result<()> {
		sources::remove(&self.name)
	}
}

impl SetDefault {
	pub async fn decoding(self) -> Result<()> {
		sources::set_default(&self.name)
	}
}

impl List {
	pub async fn decoding(self) -> Result<()> {
		let sources: Sources = sources::load()?;
		let effective: (String, String) = sources::selected(None)?;
		let output: String = serde_json::to_string_pretty(&serde_json::json!({
			"default": sources.default,
			"sources": sources.sources,
			"builtin": { "name": nexuspm_network::DEFAULT_SOURCE_NAME, "url": nexuspm_network::DEFAULT_REGISTRY_URL },
			"effective": { "name": effective.0, "url": effective.1 }
		}))
			.map_err(|_| Error::Operation { message: "Cannot serialize configured sources".to_owned() })?;
		println!("{output}");
		Ok(())
	}
}

impl SourceCommand {
	pub async fn decoding(self) -> Result<()> {
		match self {
			Self::List(command) => command.decoding().await,
			Self::Add(command) => command.decoding().await,
			Self::Remove(command) => command.decoding().await,
			Self::SetDefault(command) => command.decoding().await,
		}
	}
}
