use nexuspm_cli::Cli;

#[tokio::main]
async fn main() {
	if let Err(error) = Cli::new().decoding().await {
		eprintln!("\x1b[31merror: {}\x1b[0m", error);
		std::process::exit(1);
	}
}
