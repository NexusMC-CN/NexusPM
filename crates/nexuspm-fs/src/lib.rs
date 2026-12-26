use std::{
	fs::{self, File},
	io::Write,
	path::Path,
};

use nexuspm_error::{Error, Result};

pub fn read<P: AsRef<Path>>(path: P) -> Result<String> {
	let path: &Path = path.as_ref();
	fs::read_to_string(path).map_err(|source: std::io::Error| Error::FileOperation {
		operation: "read configuration", path: path.to_path_buf(), source,
	})
}

pub fn write<P: AsRef<Path>>(path: P, content: &str) -> Result<()> {
	let mut file: File = File::create(path)?;
	file.write_all(content.as_bytes())?;
	file.sync_data()?;
	Ok(())
}
