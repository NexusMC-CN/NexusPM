//! Registry GraphQL control plane and bounded, in-memory HTTP data plane.
//! No filesystem changes or CLI output are performed here.

mod model;
mod api;
mod loader;
pub use model::*;
pub use loader::{ResolveLoaderInput, ResolvedLoader};

use std::{collections::BTreeMap, time::Duration};

use nexuspm_error::{Error, Result};
use reqwest::{header::{HeaderMap, HeaderName, HeaderValue}, redirect::Policy, Client, Response, Url};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Built-in Registry endpoint. Source selection may override this per request.
/// NEXUSPM_REGISTRY must be set at compile time.
pub const DEFAULT_REGISTRY_URL: &str = env!("NEXUSPM_REGISTRY");
pub const DEFAULT_SOURCE_NAME: &str = "default";

// API modules use Cynic Rust fragments checked against graphql/schema.graphql.

#[derive(Clone)]
pub struct Network {
	client: Client,
	endpoint: Url,
	token: Option<String>,
	max_bytes: usize,
}

impl Network {
	/// Redirects are disabled so credentials cannot follow an untrusted redirect.
	/// HTTP is accepted for local development; production deployments should use HTTPS.
	pub fn new(endpoint: &str, token: Option<String>, timeout: Duration, max_bytes: usize) -> Result<Self> {
		if timeout.is_zero() || max_bytes == 0 {
			return Err(failure("configure", "timeout and max_bytes must be positive"));
		}
		let endpoint: Url = http_url(endpoint)?;
		let client: Client = Client::builder()
			.timeout(timeout)
			.redirect(Policy::none())
			.user_agent(concat!("NexusPM/", env!("CARGO_PKG_VERSION")))
			.build().map_err(|_| failure("configure", "cannot build HTTP client"))?;
		Ok(Self { client, endpoint, token, max_bytes })
	}

	/// Custom operations also enforce HTTP status, GraphQL errors and non-null data.
	pub async fn graphql<T: DeserializeOwned>(&self, query: &str, variables: Value) -> Result<T> {
		// Escape hatch for dynamic external operations; built-ins use generated types.
		self.send_graphql(&json!({ "query": query, "variables": variables })).await
	}

	async fn operation<V, R, T>(&self, variables: Value, build: fn(V) -> cynic::Operation<R, V>) -> Result<T>
	where V: DeserializeOwned + serde::Serialize, R: DeserializeOwned + serde::Serialize, T: DeserializeOwned {
		let variables: V = serde_json::from_value(variables).map_err(|_| failure("graphql", "invalid operation variables"))?;
		let body: cynic::Operation<R, V> = build(variables);
		let data: R = self.send_graphql(&body).await?;
		let value: Value = serde_json::to_value(data).map_err(|_| failure("graphql", "cannot convert generated response"))?;
		serde_json::from_value(value).map_err(|_| failure("graphql", "invalid domain response schema"))
	}

	async fn send_graphql<V: serde::Serialize, T: DeserializeOwned>(&self, body: &V) -> Result<T> {
		let mut request: reqwest::RequestBuilder = self.client.post(self.endpoint.clone()).json(body);
		if let Some(token) = &self.token {
			request = request.bearer_auth(token);
		}
		let response: Response = request.send().await.map_err(|_| failure("graphql", "HTTP request failed"))?;
		let bytes: Vec<u8> = self.read_response(response, 8 * 1024 * 1024).await?;
		let envelope: cynic::GraphQlResponse<T> = serde_json::from_slice(&bytes)
			.map_err(|_| failure("graphql", "invalid JSON or response schema"))?;
		if envelope.errors.as_ref().is_some_and(|errors| !errors.is_empty()) {
			// Do not echo server messages: they may contain signed URLs or secrets.
			return Err(failure("graphql", "server returned GraphQL errors; operation rejected"));
		}
		envelope.data.ok_or_else(|| failure("graphql", "missing response data"))
	}

	pub async fn search(&self, input: &SearchInput) -> Result<Page<Package>> {
		let data: SearchData = self.operation(json!({ "input": input }), api::search::build).await?;
		Ok(data.search)
	}

	pub async fn package(&self, id: &str) -> Result<Package> {
		self.find_package(id).await?.ok_or_else(|| failure("package", "package not found"))
	}

	pub async fn find_package(&self, id: &str) -> Result<Option<Package>> {
		let data: PackageData = self.operation(json!({ "id": id }), api::package::build).await?;
		Ok(data.package)
	}

	pub async fn releases(&self, package_id: &str, filter: &ReleaseFilter) -> Result<Page<Release>> {
		let data: ReleasesData = self.operation(json!({ "packageId": package_id, "filter": filter }), api::releases::build).await?;
		Ok(data.releases)
	}

	/// Registry selects latest compatible published release using source-native order.
	pub async fn latest_release(&self, package_id: &str, filter: &ReleaseFilter) -> Result<Release> {
		let data: LatestReleaseData = self.operation(json!({ "packageId": package_id, "filter": filter }), api::latest_release::build).await?;
		let release: Release = data.latest_release.ok_or_else(|| failure("latestRelease", "no compatible release"))?;
		if release.package_id != package_id { return Err(failure("latestRelease", "package identity mismatch")); }
		Ok(release)
	}

	pub async fn release(&self, id: &str) -> Result<Release> {
		let data: ReleaseData = self.operation(json!({ "id": id }), api::release::build).await?;
		data.release.ok_or_else(|| failure("release", "release not found"))
	}

	pub async fn resolve_artifact(&self, digest: &str) -> Result<DownloadTicket> {
		validate_digest(digest)?;
		let data: DownloadData = self.operation(json!({ "digest": digest }), api::resolve_artifact::build).await?;
		if data.resolve_artifact.artifact.digest != digest {
			return Err(failure("resolveArtifact", "returned artifact digest differs from request"));
		}
		Ok(data.resolve_artifact)
	}

	/// Download a raw export ZIP (no registry credentials are attached).
	pub async fn download_bytes(&self, url: &str) -> Result<Vec<u8>> {
		self.download_with_headers(url, &BTreeMap::new(), None).await
	}

	/// `expected` must come from the trusted lockfile, not from a fresh download URL.
	pub async fn download_artifact(&self, ticket: &DownloadTicket, expected: &Artifact) -> Result<Vec<u8>> {
		if ticket.artifact.digest != expected.digest || ticket.artifact.size != expected.size {
			return Err(failure("download", "ticket does not match locked artifact"));
		}
		validate_digest(&expected.digest)?;
		let bytes: Vec<u8> = self.download_with_headers(&ticket.url, &ticket.headers, Some(expected.size)).await?;
		verify(&bytes, &expected.digest, expected.size)?;
		Ok(bytes)
	}

	async fn download_with_headers(&self, url: &str, headers: &BTreeMap<String, String>, size: Option<u64>) -> Result<Vec<u8>> {
		if size.is_some_and(|value: u64| value > self.max_bytes as u64) {
			return Err(failure("download", "artifact exceeds memory limit"));
		}
		let response: Response = self.client.get(http_url(url)?).headers(parse_headers(headers)?)
			.send().await.map_err(|_| failure("download", "HTTP request failed"))?;
		let limit: usize = size.map_or(self.max_bytes, |value: u64| value as usize);
		self.read_response(response, limit).await
	}

	async fn read_response(&self, mut response: Response, limit: usize) -> Result<Vec<u8>> {
		check_status(&response)?;
		if response.content_length().is_some_and(|size: u64| size > limit as u64) {
			return Err(failure("read", "response exceeds memory limit"));
		}
		let mut bytes: Vec<u8> = Vec::new();
		while let Some(chunk) = response.chunk().await.map_err(|_| failure("read", "response body interrupted"))? {
			if chunk.len() > limit.saturating_sub(bytes.len()) {
				return Err(failure("read", "response exceeds memory limit"));
			}
			bytes.extend_from_slice(&chunk);
		}
		Ok(bytes)
	}
}

#[derive(Deserialize)]
struct SearchData { search: Page<Package> }
#[derive(Deserialize)]
struct PackageData { package: Option<Package> }
#[derive(Deserialize)]
struct ReleasesData { releases: Page<Release> }
#[derive(Deserialize)]
struct ReleaseData { release: Option<Release> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LatestReleaseData { latest_release: Option<Release> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DownloadData { resolve_artifact: DownloadTicket }
fn failure(operation: &'static str, message: &str) -> Error {
	Error::Network { operation, message: message.to_owned() }
}

fn http_url(value: &str) -> Result<Url> {
	let url: Url = Url::parse(value).map_err(|_| failure("url", "invalid URL"))?;
	if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none()
		|| !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
		return Err(failure("url", "expected HTTP(S) URL without credentials or fragment"));
	}
	Ok(url)
}

fn check_status(response: &Response) -> Result<()> {
	if response.status().is_success() {
		Ok(())
	} else {
		Err(failure("http", &format!("unexpected HTTP status {}", response.status().as_u16())))
	}
}

fn parse_headers(values: &BTreeMap<String, String>) -> Result<HeaderMap> {
	let mut headers: HeaderMap = HeaderMap::new();
	for (name, value) in values {
		let name: HeaderName = HeaderName::from_bytes(name.as_bytes()).map_err(|_| failure("headers", "invalid header name"))?;
		if matches!(name.as_str(), "host" | "content-length" | "transfer-encoding" | "connection" | "range" | "accept-encoding") {
			return Err(failure("headers", "transport-controlled header is forbidden"));
		}
		let mut value: HeaderValue = HeaderValue::from_str(value).map_err(|_| failure("headers", "invalid header value"))?;
		value.set_sensitive(true);
		headers.insert(name, value);
	}
	Ok(headers)
}

fn validate_digest(digest: &str) -> Result<()> {
	if digest.len() != 64 || !digest.bytes().all(|byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) {
		return Err(failure("integrity", "expected 64 lowercase hexadecimal SHA-256 characters"));
	}
	Ok(())
}

fn verify(bytes: &[u8], digest: &str, size: u64) -> Result<()> {
	validate_digest(digest)?;
	if bytes.len() as u64 != size || format!("{:x}", Sha256::digest(bytes)) != digest {
		return Err(failure("integrity", "artifact size or SHA-256 mismatch"));
	}
	Ok(())
}
