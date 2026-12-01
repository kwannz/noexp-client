use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::process::ExitCode;

use server::ServerConfig;

fn parse_config_from_args() -> Result<ServerConfig, String> {
    let mut config = ServerConfig::from_entrypoint_env()?;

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
            "--lan" => {
                config.allow_lan = true;
                config.bind_addr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
            }
            "--bind" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "Missing value for --bind".to_string())?;
                let ip: IpAddr = raw
                    .trim()
                    .parse()
                    .map_err(|_| format!("Invalid --bind IP address '{raw}'"))?;
                config.bind_addr = ip;
                if ip.is_unspecified() || !ip.is_loopback() {
                    config.allow_lan = true;
                }
            }
            "--allowed-host" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "Missing value for --allowed-host".to_string())?;
                for host in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    config.allowed_hosts.push(host.to_string());
                }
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

    let lan_banner = if started.lan_enabled() {
        if started.lan_urls().is_empty() {
            format!("\nLAN mode enabled (bound {})", started.addr())
        } else {
            format!(
                "\nLAN URL(s) (bound {}): {}",
                started.addr(),
                started.lan_urls().join(", ")
            )
        }
    } else {
        String::new()
    };

    if writeln!(
        std::io::stdout(),
        "noexp HTTP shell listening at {}{lan_banner}\nOpen (single-use token): {}\nManual Web unlock code (session): {}",
        started.base_url(),
        started.bootstrap_url(),
        started.access_code()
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
