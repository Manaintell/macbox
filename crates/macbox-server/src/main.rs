//! `macboxd`: the macbox multi-session HTTP daemon. See docs/SERVER.md.

use std::io::Read as _;
use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Context as _;
use clap::{Parser, ValueEnum};
use macbox_server::{DaemonOptions, ServerConfig, TokenStore};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum LogFormat {
    Json,
    Text,
}

/// macboxd: multi-session macbox daemon (HTTP JSON API).
///
/// Tokens come from MACBOXD_TOKENS_FILE (one sha256 hex hash per line, optional label) and/or
/// MACBOXD_TOKEN (plaintext, hashed at startup). The daemon refuses to start without tokens
/// unless --insecure-dev is given.
#[derive(Debug, Parser)]
#[command(name = "macboxd", version)]
struct Args {
    /// Path to macboxd.toml (defaults apply when omitted).
    #[arg(long, short)]
    config: Option<PathBuf>,
    /// Override `listen` from the config file.
    #[arg(long)]
    listen: Option<SocketAddr>,
    /// Override `data_dir` from the config file.
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Run without any API token (every client is owner "insecure-dev"). Local testing only.
    #[arg(long)]
    insecure_dev: bool,
    /// Log format on stderr.
    #[arg(long, value_enum, default_value = "json")]
    log_format: LogFormat,
    /// Read a token from stdin, print its sha256 hex hash (for MACBOXD_TOKENS_FILE) and exit.
    #[arg(long)]
    hash_token: bool,
}

fn init_tracing(format: LogFormat) {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr);
    match format {
        LogFormat::Json => builder
            .json()
            .flatten_event(true)
            .with_current_span(false)
            .init(),
        LogFormat::Text => builder.init(),
    }
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    if args.hash_token {
        let mut tok = String::new();
        std::io::stdin()
            .read_to_string(&mut tok)
            .context("reading token from stdin")?;
        let tok = tok.trim();
        anyhow::ensure!(!tok.is_empty(), "no token on stdin");
        println!(
            "{}",
            macbox_server::auth::to_hex(&macbox_server::auth::hash_token(tok))
        );
        return Ok(());
    }
    // Read the tokens and remove MACBOXD_TOKEN from the environment while this process is
    // still single-threaded (before the tokio runtime exists), so builds and other children
    // never inherit the plaintext token.
    let tokens = TokenStore::from_env_scrubbed();
    init_tracing(args.log_format);
    let tokens = tokens?;
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("starting the tokio runtime")?
        .block_on(run(args, tokens))
}

async fn run(args: Args, tokens: TokenStore) -> anyhow::Result<()> {
    let mut cfg = match &args.config {
        Some(p) => ServerConfig::load(p)?,
        None => {
            let mut c = ServerConfig::default();
            c.macbox.apply_env();
            c
        }
    };
    if let Some(l) = args.listen {
        cfg.listen = l;
    }
    if let Some(d) = args.data_dir {
        cfg.data_dir = d;
    }
    let daemon = macbox_server::daemon::bind(DaemonOptions {
        config: cfg,
        tokens,
        insecure_dev: args.insecure_dev,
    })
    .await?;
    daemon.serve(macbox_server::daemon::shutdown_signal()).await
}
