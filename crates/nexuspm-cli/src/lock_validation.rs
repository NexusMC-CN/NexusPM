use std::collections::BTreeSet;
use nexuspm_config::Config;
use nexuspm_error::Result;
use crate::project::{error, Lock};

pub fn validate(config: &Config, lock: &Lock) -> Result<()> {
	if config.dependencies.len() != lock.dependencies.len() { return Err(error("Dependency/lock set mismatch; run install")); }
	for (id, dependency) in &config.dependencies {
		let entry: &crate::project::LockedDependency = lock.dependencies.get(id).ok_or_else(|| error("Missing locked dependency"))?;
		if entry.release.package_id != *id || entry.source != dependency.source { return Err(error("Locked dependency identity mismatch")); }
		if dependency.dependency_type != "modpack" {
			for artifact in &entry.release.artifacts {
				if !lock.files.values().any(|file: &crate::project::Managed| file.owner == *id && file.artifact.as_ref().is_some_and(|item: &nexuspm_network::Artifact| item.digest == artifact.digest && file.sha256 == artifact.digest)) {
					return Err(error("Locked artifact has no managed file"));
				}
			}
		}
	}
	let mut paths: BTreeSet<String> = BTreeSet::new();
	for file in lock.files.values() {
		if !paths.insert(file.path.to_lowercase()) { return Err(error("Case-colliding managed paths")); }
		if let Some(id) = file.owner.strip_prefix("file:") {
			let definition: &nexuspm_config::File = config.files.get(id).ok_or_else(|| error("Managed file has no definition"))?;
			if definition.destination != file.path { return Err(error("Managed file destination mismatch")); }
		} else {
			let dependency: &crate::project::LockedDependency = lock.dependencies.get(&file.owner).ok_or_else(|| error("Managed file has no owner dependency"))?;
			let artifact: &nexuspm_network::Artifact = file.artifact.as_ref().ok_or_else(|| error("Managed dependency file lacks artifact"))?;
			if artifact.digest != file.sha256 || !dependency.release.artifacts.iter().any(|item: &nexuspm_network::Artifact| item.digest == artifact.digest) { return Err(error("Managed artifact mismatch")); }
		}
	}
	for definition in config.files.values() {
		if let Some(id) = definition.source.dependency() {
			let dependency: &nexuspm_config::Dependencies = config.dependencies.get(id).ok_or_else(|| error("File source references undeclared dependency"))?;
			if dependency.dependency_type != "modpack" { return Err(error("File archive source must reference a modpack dependency")); }
		}
		let file: &crate::project::Managed = lock.files.get(&definition.destination).ok_or_else(|| error("Configured file is not locked"))?;
		if file.owner != format!("file:{}", definition.id) { return Err(error("Configured file owner mismatch")); }
	}
	Ok(())
}
