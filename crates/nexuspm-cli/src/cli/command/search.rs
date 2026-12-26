use nexuspm_error::{Error, Result};
use nexuspm_network::{Network, Package, Page, SearchInput};
use serde_json::{Value, json};

use crate::sources;

use clap::Args;

#[derive(Args, Debug)]
pub struct Search {
	/// Search query
	pub query: String,
	/// Filter by content type
	#[arg(long = "type", value_name = "type")]
	pub package_type: Option<String>,
	/// Filter by game version
	#[arg(long, value_name = "version")]
	pub game_version: Option<String>,
	/// Filter by loader
	#[arg(long, value_name = "loader")]
	pub loader: Option<String>,
	/// Filter by a concrete loader version
	#[arg(long)]
	pub loader_version: Option<String>,
	/// Specify the repository to search
	#[arg(long, value_name = "source")]
	pub source: Option<String>,
	/// Limit the number of results
	#[arg(long, value_name = "number")]
	pub limit: Option<usize>,
}

impl Search {
	pub async fn decoding(self) -> Result<()> {
		let first: Option<u32> = self.limit.map(|limit: usize| -> Result<u32> {
			let limit: u32 = u32::try_from(limit).map_err(|_| Error::Operation {
				message: "Search limit exceeds the supported u32 range".to_owned(),
			})?;
			if limit == 0 {
				return Err(Error::Operation { message: "Search limit must be positive".to_owned() });
			}
			Ok(limit)
		}).transpose()?;
		let input: SearchInput = SearchInput {
			query: self.query,
			content_type: self.package_type,
			minecraft_version: self.game_version,
			loader: self.loader,
			loader_version: self.loader_version,
			first,
			after: None,
		};
		let network: Network = sources::network(self.source.as_deref(), None)?;
		let page: Page<Package> = network.search(&input).await?;
		let value: Value = json!({
			"nodes": page.nodes,
			"pageInfo": {
				"endCursor": page.page_info.end_cursor,
				"hasNextPage": page.page_info.has_next_page,
			},
		});
		let output: String = serde_json::to_string_pretty(&value)
			.map_err(|_| Error::Operation { message: "Cannot serialize search results".to_owned() })?;
		println!("{output}");
		Ok(())
	}
}
