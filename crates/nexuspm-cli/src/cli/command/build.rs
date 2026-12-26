use std::{env, path::PathBuf};

use clap::Args;
use nexuspm_error::{Error, Result};
use nexuspm_pack::{Limits, Pack};
use serde_json::{json, Value};

#[derive(Args, Debug)]
pub struct Build {
	/// Specify the build output path
	#[arg(long, value_name = "path")]
	pub output: Option<PathBuf>,
	/// Specify the artifact format
	#[arg(long, default_value = "zip", value_name = "format")]
	pub format: String,
	/// Confirm the manifest version (version overrides are not supported)
	#[arg(long, value_name = "version")]
	pub version: Option<String>,
}

impl Build {
	pub async fn decoding(self) -> Result<()> {
		if self.format != "zip" {
			return Err(Error::Operation {
				message: "Only the zip artifact format is supported".to_owned(),
			});
		}
		let cwd: PathBuf = env::current_dir()?;
		let pack: Pack = Pack::from_project(&cwd, Limits::default())?;
		if self.version.as_ref().is_some_and(|version: &String| version != &pack.config().package.version) {
			return Err(Error::Operation {
				message: "Version overrides are not supported: update the project manifest and regenerate its lockfile before building".to_owned(),
			});
		}
		// Retain the original manifest and lock text; even a same-version override
		// must not silently discard unknown manifest fields or invalidate the lock.
		let mut output: PathBuf = self.output.unwrap_or_else(|| cwd.join("NexusPM.zip"));
		if output.is_dir() {
			output = output.join("NexusPM.zip");
		}
		pack.save(&output)?;
		let result: Value = json!({
			"output": output,
			"format": "zip",
			"packageId": pack.config().package.id,
			"version": pack.config().package.version,
		});
		let json: String = serde_json::to_string_pretty(&result).map_err(|_| Error::Operation {
			message: "Cannot serialize build result".to_owned(),
		})?;
		println!("{}", json);
		Ok(())
	}
}
