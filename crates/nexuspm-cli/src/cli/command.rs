mod init;
mod search;
mod info;
mod add;
mod remove;
mod install;
mod ci;
mod update;
mod verify;
mod source;
mod build;
mod pack;
mod publish;

pub use init::Init;
pub use search::Search;
pub use info::Info;
pub use add::Add;
pub use remove::Remove;
pub use install::Install;
pub use ci::Ci;
pub use update::Update;
pub use verify::Verify;
pub use source::Source;
pub use build::Build;
pub use pack::Pack;
pub use publish::Publish;

use clap::Subcommand;
use nexuspm_error::Result;

#[derive(Subcommand, Debug)]
pub enum Command {
	/// Initialize a NexusPM project
	Init(Init),
	/// Search for content packages
	Search(Search),
	/// Show content package details
	Info(Info),
	/// Add a content package dependency
	Add(Add),
	/// Remove a content package dependency
	Remove(Remove),
	/// Install project dependencies
	#[command(alias = "i")]
	Install(Install),
	/// Reinstall locked managed files, preserving configuration and user files
	Ci(Ci),
	/// Update project dependencies
	Update(Update),
	/// Verify installed content
	Verify(Verify),
	/// Manage content package repositories
	Source(Source),
	/// Build a content package
	Build(Build),
	/// Archive project with interactive confirmation of undeclared mods/config files
	Pack(Pack),
	/// Reserved publishing command (not implemented yet)
	Publish(Publish),
}
impl Command {
	pub async fn decoding(self) -> Result<()> {
		match self {
			Self::Init(command) => command.decoding().await,
			Self::Search(command) => command.decoding().await,
			Self::Info(command) => command.decoding().await,
			Self::Add(command) => command.decoding().await,
			Self::Remove(command) => command.decoding().await,
			Self::Install(command) => command.decoding().await,
			Self::Ci(command) => command.decoding().await,
			Self::Update(command) => command.decoding().await,
			Self::Verify(command) => command.decoding().await,
			Self::Source(command) => command.decoding().await,
			Self::Build(command) => command.decoding().await,
			Self::Pack(command) => command.decoding().await,
			Self::Publish(command) => command.decoding().await,
		}
	}
}
