use std::{
	error::Error as StdError,
	fmt::{self, Display, Formatter},
	io,
};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
	Network { operation: &'static str, message: String },
	Pack { message: String },
	Operation { message: String },
	ConfigAlreadyInitialized,
	ConfigNotInitialized,
	ConfigLockPoisoned,
	DuplicateConfigId { collection: &'static str, id: String },
	Io(io::Error),
	FileOperation { operation: &'static str, path: std::path::PathBuf, source: io::Error },
	Cli(clap::Error),
	ConfigParse(basic_toml::Error),
}

impl Display for Error {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
		match self {
			Self::Operation { message } => formatter.write_str(message),
			Self::Pack { message } => write!(formatter, "Invalid NexusPM pack: {}", message),
			Self::Network { operation, message } => {
				write!(formatter, "Network operation '{}' failed: {}", operation, message)
			},
			Self::ConfigAlreadyInitialized => {
				formatter.write_str("Configuration files are already initialized")
			},
			Self::ConfigNotInitialized => {
				formatter.write_str("Configuration files are not initialized; call init first")
			},
			Self::ConfigLockPoisoned => {
				formatter.write_str("The configuration file mutex is poisoned")
			},
			Self::DuplicateConfigId { collection, id } => {
				write!(formatter, "Duplicate id '{}' in '{}'", id, collection)
			},
			Self::Io(error) => write!(formatter, "I/O operation failed: {} ({:?})", error, error.kind()),
			Self::FileOperation { operation, path, source } => write!(formatter, "Cannot {} '{}': {} ({:?})", operation, path.display(), source, source.kind()),
			Self::Cli(error) => Display::fmt(error, formatter),
			Self::ConfigParse(error) => write!(formatter, "Failed to parse configuration: {}", error),
		}
	}
}

impl StdError for Error {
	fn source(&self) -> Option<&(dyn StdError + 'static)> {
		match self {
			Self::Io(error) => Some(error),
			Self::FileOperation { source, .. } => Some(source),
			Self::Cli(error) => Some(error),
			Self::ConfigParse(error) => Some(error),
			_ => None,
		}
	}
}

impl From<io::Error> for Error {
	fn from(error: io::Error) -> Self {
		Self::Io(error)
	}
}

impl From<clap::Error> for Error {
	fn from(error: clap::Error) -> Self {
		Self::Cli(error)
	}
}

impl From<basic_toml::Error> for Error {
	fn from(error: basic_toml::Error) -> Self {
		Self::ConfigParse(error)
	}
}
