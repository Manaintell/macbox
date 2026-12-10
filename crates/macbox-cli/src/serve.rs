//! `macbox serve`: the macboxd daemon in this process ([`macbox_server::daemon`]).

use std::io::Write as _;
use std::path::Path;

use macbox_server::{DaemonOptions, ServerConfig, TokenStore};
use serde_json::json;

use crate::cli::ServeArgs;
use crate::commands::{load_config, Outcome};

/// The server configuration for `args`: `--server-config`, else defaults with the session
/// defaults taken from macbox.toml (`--config` / discovery), then `--listen` / `--data-dir`.
pub fn server_config(
    macbox_config: Option<&Path>,
    args: &ServeArgs,
) -> anyhow::Result<ServerConfig> {
    let mut cfg = match &args.server_config {
        Some(p) => ServerConfig::load(p)?,
        None => ServerConfig {
            macbox: load_config(macbox_config)?,
            ..ServerConfig::default()
        },
    };
    if let Some(l) = args.listen {
        cfg.listen = l;
    }
    if let Some(d) = &args.data_dir {
        cfg.data_dir = d.clone();
    }
    Ok(cfg)
}

/// Bind, print the URL, serve until Ctrl-C / SIGTERM, then stop every session.
pub async fn serve(
    macbox_config: Option<&Path>,
    args: &ServeArgs,
    json_out: bool,
) -> anyhow::Result<Outcome> {
    let config = server_config(macbox_config, args)?;
    let tokens = TokenStore::from_env()?;
    let daemon = macbox_server::daemon::bind(DaemonOptions {
        config,
        tokens,
        insecure_dev: args.insecure_dev,
    })
    .await?;
    let addr = daemon.local_addr()?;
    let url = format!("http://{addr}/");
    {
        let mut out = std::io::stdout().lock();
        if json_out {
            let _ = writeln!(out, "{}", json!({"url": url, "listen": addr}));
        } else {
            let _ = writeln!(
                out,
                "macboxd serving at {url} (API under /v1, Ctrl-C to stop)"
            );
        }
        let _ = out.flush();
    }
    daemon
        .serve(macbox_server::daemon::shutdown_signal())
        .await?;
    Ok(Outcome::silent())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_sources_and_overrides() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("macbox.toml");
        std::fs::write(&m, "[vphone]\ncpus = 3\n").unwrap();
        let args = ServeArgs {
            server_config: None,
            listen: Some("127.0.0.1:0".parse().unwrap()),
            data_dir: Some(d.path().join("data")),
            insecure_dev: true,
        };
        let c = server_config(Some(&m), &args).unwrap();
        assert_eq!(c.macbox.vphone.cpus, 3);
        assert_eq!(c.listen.port(), 0);
        assert_eq!(c.data_dir, d.path().join("data"));

        let s = d.path().join("macboxd.toml");
        std::fs::write(
            &s,
            "listen = \"127.0.0.1:9123\"\n[macbox.vphone]\ncpus = 5\n",
        )
        .unwrap();
        let args = ServeArgs {
            server_config: Some(s),
            listen: None,
            data_dir: None,
            insecure_dev: false,
        };
        let c = server_config(Some(&m), &args).unwrap();
        assert_eq!((c.listen.port(), c.macbox.vphone.cpus), (9123, 5));
    }
}
