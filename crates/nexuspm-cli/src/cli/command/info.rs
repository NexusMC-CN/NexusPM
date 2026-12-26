use std::collections::BTreeSet;

use nexuspm_error::{Error, Result};
use nexuspm_network::{Network, Package, Page, Release, ReleaseFilter};
use serde_json::Value;

use crate::sources;

use clap::Args;

#[derive(Args, Debug)]
pub struct Info {
	/// Content package ID
	pub package: String,
	/// Specify the version to inspect
	#[arg(long, value_name = "version")]
	pub version: Option<String>,
	/// Specify the content repository
	#[arg(long, value_name = "source")]
	pub source: Option<String>,
}

fn failure(message: &str) -> Error {
	Error::Operation { message: message.to_owned() }
}

impl Info {
	pub async fn decoding(self) -> Result<()> {
		let network: Network = sources::network(self.source.as_deref(), None)?;
		let package: Package = network.package(&self.package).await?;
		let value: Value = match self.version {
			None => serde_json::to_value(&package)
				.map_err(|_| failure("Cannot serialize package information"))?,
			Some(version) => {
				let mut filter: ReleaseFilter = ReleaseFilter { first: Some(100), ..ReleaseFilter::default() };
				let mut cursors: BTreeSet<String> = BTreeSet::new();
				let mut candidate: Option<Release> = None;
				loop {
					let page: Page<Release> = network.releases(&package.id, &filter).await?;
					for release in page.nodes {
						if release.package_id != package.id {
							return Err(failure("Registry returned a release for a different package"));
						}
						if release.version == version {
							if candidate.is_some() {
								return Err(failure("Multiple releases match the exact version; registry result is ambiguous"));
							}
							candidate = Some(release);
						}
					}
					if !page.page_info.has_next_page {
						break;
					}
					let cursor: String = page.page_info.end_cursor
						.filter(|cursor: &String| !cursor.is_empty())
						.ok_or_else(|| failure("Registry pagination is missing a cursor"))?;
					if !cursors.insert(cursor.clone()) {
						return Err(failure("Registry pagination repeated a cursor"));
					}
					filter.after = Some(cursor);
				}
				let release: Release = candidate.ok_or_else(|| failure("No release matches the exact requested version"))?;
				serde_json::to_value(&release).map_err(|_| failure("Cannot serialize release information"))?
			},
		};
		let output: String = serde_json::to_string_pretty(&value)
			.map_err(|_| failure("Cannot serialize package information"))?;
		println!("{output}");
		Ok(())
	}
}
