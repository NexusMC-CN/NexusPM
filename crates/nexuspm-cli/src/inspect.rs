//! Run the native metadata inspector without blocking Tokio's async workers.
use std::num::TryFromIntError;

use nexusmeta_inspect::{InspectError, Report};
use nexuspm_error::{Error, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::task::{self, JoinError, JoinHandle};

/// Preserve the inspector's complete report, including non-success statuses.
/// `invalid` and `unrecognized` are report data, not inspector call failures.
pub async fn inspect(filename: String, bytes: Vec<u8>) -> Result<Value> {
	let worker: JoinHandle<Result<Value>> = task::spawn_blocking(move || -> Result<Value> {
		let input_size: i64 = i64::try_from(bytes.len()).map_err(|error: TryFromIntError| Error::Operation {
			message: format!("Cannot represent metadata input size: {error}"),
		})?;
		let input_sha256: String = format!("{:x}", Sha256::digest(&bytes));
		let report: Report = nexusmeta_inspect::inspect_bytes(&filename, &bytes)
			.map_err(|error: InspectError| Error::Operation {
				message: format!("Metadata inspection failed: {error}"),
			})?;

		// These are the four statuses emitted by the Go resource report v1.
		if !matches!(report.status.as_str(), "complete" | "partial" | "invalid" | "unrecognized") {
			return Err(Error::Operation {
				message: format!("Unknown metadata report status: {}", report.status),
			});
		}
		if report.input_sha256 != input_sha256 {
			return Err(Error::Operation {
				message: "Metadata report SHA256 does not match the inspected bytes".to_owned(),
			});
		}
		if report.input_size != input_size {
			return Err(Error::Operation {
				message: "Metadata report size does not match the inspected bytes".to_owned(),
			});
		}

		serde_json::to_value(report).map_err(|error: serde_json::Error| Error::Operation {
			message: format!("Cannot serialize metadata report: {error}"),
		})
	});

	worker.await.map_err(|error: JoinError| Error::Operation {
		message: format!("Metadata inspection worker failed: {error}"),
	})?
}
