use std::path::PathBuf;

use clap::Args;
use nexuspm_error::{Error, Result};

/// Reserved publishing command; implementation is deferred.
#[derive(Args, Debug)]
pub struct Publish {
	/// Artifact path (reserved; no file is read)
	pub artifact: PathBuf,
	/// Publishing repository (reserved)
	#[arg(long, value_name = "source")]
	pub source: Option<String>,
	/// Release tag (reserved)
	#[arg(long, value_name = "tag")]
	pub tag: Option<String>,
	/// Authentication token (reserved)
	#[arg(long, value_name = "token")]
	pub token: Option<String>,
}

impl Publish {
	pub async fn decoding(self) -> Result<()> {
		// TODO: implement registration, upload and publication after the protocol is finalized.
		Err(Error::Operation {
			message: "publish is not implemented yet; no files were read and no network requests were made".to_owned(),
		})
	}
}
