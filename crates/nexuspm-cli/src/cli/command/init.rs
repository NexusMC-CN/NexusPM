use std::{
	env,
	ffi::OsStr,
	fs::{self, File, OpenOptions},
	io::{self, Error as IoError, ErrorKind, IsTerminal, Write},
	path::PathBuf,
};

use clap::Args;
use nexuspm_config::Config;
use nexuspm_error::{Error, Result};
use serde::Serialize;

#[derive(Args, Debug)]
pub struct Init {
	#[arg(long)]
	pub name: Option<String>,
	#[arg(long, default_value = "minecraft")]
	pub game: String,
	#[arg(long)]
	pub path: Option<PathBuf>,
	/// Reserved: never overwrite an existing manifest
	#[arg(long)]
	pub force: bool,
	#[arg(long)]
	pub version: Option<String>,
	/// Minecraft version; prompts when omitted
	#[arg(long = "minecraft-version", alias = "game-version")]
	pub game_version: Option<String>,
	/// Loader declaration, e.g. fabric@0.16.10 or fabric@latest
	#[arg(long, value_name = "TYPE@VERSION")]
	pub loader: Option<String>,
	/// Compatibility option: combine --loader fabric with --loader-version 0.16.10
	#[arg(long)]
	pub loader_version: Option<String>,
	/// Registry source for loader version validation
	#[arg(long)]
	pub source: Option<String>,
}

#[derive(Serialize)]
struct Manifest {
	#[serde(rename = "schemaVersion")]
	schema_version: u8,
	package: Package,
	minecraft: Minecraft,
}
#[derive(Serialize)]
struct Package { id: String, name: String, version: String }
#[derive(Serialize)]
struct Minecraft { version: String, loader: Loader }
#[derive(Serialize)]
struct Loader {
	#[serde(rename = "type")]
	loader_type: String,
	version: String,
}

fn failure(message: &str) -> Error { Error::Operation { message: message.to_owned() } }

fn prompt(label: &str, default: Option<&str>) -> Result<String> {
	if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
		return Err(failure("Missing init parameters in non-interactive mode; pass --minecraft-version <version> --loader <type@version> (and --name/--version as needed)"));
	}
	loop {
		print!("{}{}: ", label, default.map(|text: &str| format!(" ({})", text)).unwrap_or_default());
		io::stdout().flush()?;
		let mut line: String = String::new();
		if io::stdin().read_line(&mut line)? == 0 { return Err(failure("Initialization cancelled: end of input")); }
		let value: &str = line.trim();
		if !value.is_empty() { return Ok(value.to_owned()); }
		if let Some(value) = default { return Ok(value.to_owned()); }
		println!("A value is required.");
	}
}

fn validate_value(value: &str, label: &str) -> Result<()> {
	if value.trim().is_empty() || value.trim() != value || value.chars().any(|character: char| character.is_control()) {
		return Err(failure(&format!("{} must be nonempty without surrounding whitespace or control characters", label)));
	}
	Ok(())
}

fn parse_loader(specification: &str, separate_version: Option<&str>) -> Result<Loader> {
	let (kind, embedded): (&str, Option<&str>) = match specification.split_once('@') {
		Some((kind, version)) => (kind, Some(version)),
		None => (specification, None),
	};
	validate_value(kind, "Loader type")?;
	if !matches!(kind, "fabric" | "forge" | "neoforge" | "quilt" | "vanilla") {
		return Err(failure("Unsupported loader type; expected fabric, forge, neoforge, quilt or vanilla"));
	}
	if embedded.is_some() && separate_version.is_some() { return Err(failure("Use either --loader type@version or --loader-version, not both")); }
	let version: String = match embedded.or(separate_version) {
		Some(value) => value.to_owned(),
		None => prompt("Loader version", Some("@latest"))?,
	};
	validate_value(&version, "Loader version")?;
	let version: String = if matches!(version.as_str(), "latest" | "@latest") { "@latest".to_owned() } else {
		if version.contains('@') || version.chars().any(char::is_whitespace) { return Err(failure("Loader version must be a concrete version or @latest")); }
		version
	};
	Ok(Loader { loader_type: kind.to_owned(), version })
}

impl Init {
	pub async fn decoding(self) -> Result<()> {
		if self.force { return Err(failure("--force is not supported; init never overwrites an existing NexusPM.toml")); }
		if self.game != "minecraft" { return Err(failure("Only the minecraft game is supported")); }
		let cwd: PathBuf = env::current_dir()?;
		let directory: PathBuf = match self.path {
			Some(path) if path.is_absolute() => path,
			Some(path) => cwd.join(path),
			None => cwd,
		};
		let path: PathBuf = directory.join("NexusPM.toml");
		if fs::symlink_metadata(&path).is_ok() { return Err(failure("NexusPM.toml already exists; init never overwrites it")); }
		let suggested_name: String = directory.file_name().and_then(|name: &OsStr| name.to_str())
			.filter(|name: &&str| *name != ".").unwrap_or("nexuspm-project").to_owned();
		// Fully specified Minecraft/loader arguments are suitable for CI. Missing
		// required arguments trigger npm-init-style terminal questions, not defaults.
		let interactive: bool = self.game_version.is_none() || self.loader.is_none();
		let name: String = match self.name {
			Some(value) => value,
			None if interactive => prompt("Package name", Some(&suggested_name))?,
			None => suggested_name,
		};
		let version: String = match self.version {
			Some(value) => value,
			None if interactive => prompt("Package version", Some("0.1.0"))?,
			None => "0.1.0".to_owned(),
		};
		let minecraft_version: String = match self.game_version {
			Some(value) => value,
			None => prompt("Minecraft version", None)?,
		};
		let specification: String = match self.loader {
			Some(value) => value,
			None => prompt("Minecraft loader (type@version)", Some("fabric@latest"))?,
		};
		validate_value(&name, "Package name")?;
		validate_value(&version, "Package version")?;
		validate_value(&minecraft_version, "Minecraft version")?;
		let declaration: Loader = parse_loader(&specification, self.loader_version.as_deref())?;
		let network: nexuspm_network::Network = crate::sources::network(self.source.as_deref(), None)?;
		let resolved: nexuspm_network::ResolvedLoader = network.resolve_loader(&nexuspm_network::ResolveLoaderInput {
			minecraft_version: minecraft_version.clone(), loader: declaration.loader_type, version: declaration.version,
		}).await?;
		let loader: Loader = Loader { loader_type: resolved.loader, version: resolved.version };
		println!("Validated loader: {}@{} (Minecraft {})", loader.loader_type, loader.version, minecraft_version);
		let manifest: Manifest = Manifest {
			schema_version: 1,
			package: Package { id: name.clone(), name, version },
			minecraft: Minecraft { version: minecraft_version, loader },
		};
		let content: String = basic_toml::to_string(&manifest).map_err(|_| failure("Cannot serialize initial project configuration"))?;
		let _: Config = Config::new(content.clone())?;
		if interactive {
			println!("\n{}\n", content);
			let answer: String = prompt("Write NexusPM.toml? [yes/no]", Some("yes"))?;
			if !matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes") { return Err(failure("Initialization cancelled; no configuration written")); }
		}
		fs::create_dir_all(&directory)?;
		let directory: PathBuf = fs::canonicalize(directory)?;
		let path: PathBuf = directory.join("NexusPM.toml");
		let mut file: File = OpenOptions::new().write(true).create_new(true).open(&path)
			.map_err(|cause: IoError| if cause.kind() == ErrorKind::AlreadyExists { failure("NexusPM.toml already exists") }
			else { Error::FileOperation { operation: "create project configuration", path: path.clone(), source: cause } })?;
		file.write_all(content.as_bytes())?;
		file.sync_all()?;
		println!("Created {}", path.display());
		Ok(())
	}
}
