use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use server::{ServerConfig, DEFAULT_SERVER_PORT};

fn parse_config_from_args() -> Result<ServerConfig, String> {
    let mut config = ServerConfig {
        db_path: PathBuf::from("prism_workspace.db"),
        dist_dir: PathBuf::from("dist"),
        port: DEFAULT_SERVER_PORT,
    };

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "Missing value for --port".to_string())?;
                config.port = raw
                    .parse::<u16>()
                    .map_err(|_| format!("Invalid --port value '{raw}'"))?;
            }
            "--db" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "Missing value for --db".to_string())?;
                config.db_path = PathBuf::from(raw);
            }
            "--dist" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "Missing value for --dist".to_string())?;
                config.dist_dir = PathBuf::from(raw);
            }
            other if !other.starts_with("--") => {
                config.db_path = PathBuf::from(other);
            }
            unknown => {
                return Err(format!("Unknown argument: {unknown}"));
            }
        }
    }

    Ok(config)
}

#[tokio::main]
async fn main() -> ExitCode {
    let config = match parse_config_from_args() {
        Ok(cfg) => cfg,
        Err(err) => {
            if writeln!(std::io::stderr(), "noexp server argument error: {err}").is_err() {
                return ExitCode::from(2);
            }
            return ExitCode::from(2);
        }
    };

    let started = match server::start_server(config).await {
        Ok(srv) => srv,
        Err(err) => {
            if writeln!(std::io::stderr(), "noexp server failed to start: {err}").is_err() {
                return ExitCode::FAILURE;
            }
            return ExitCode::FAILURE;
        }
    };

    if writeln!(
        std::io::stdout(),
        "noexp HTTP shell listening at {}\nOpen (single-use token): {}",
        started.base_url(),
        started.bootstrap_url()
    )
    .is_err()
    {
        return ExitCode::FAILURE;
    }

    if let Err(err) = tokio::signal::ctrl_c().await {
        if writeln!(std::io::stderr(), "Failed to listen for Ctrl-C: {err}").is_err() {
            return ExitCode::FAILURE;
        }
        return ExitCode::FAILURE;
    }

    if let Err(err) = started.shutdown().await {
        if writeln!(std::io::stderr(), "noexp server shutdown error: {err}").is_err() {
            return ExitCode::FAILURE;
        }
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
