//! `macbox`: build, sign and drive Apple apps from a Linux sandbox.
//!
//! Output goes to stdout (human text, or JSON with `--json`); logs, warnings and errors go to
//! stderr so stdout stays machine-readable (and MCP-protocol-clean for `macbox mcp`).
//!
//! Exit codes: 0 ok, 1 error (including a failed `bench` scenario), 2 usage, 3 unsupported
//! operation, 4 required tool missing.

mod bench;
mod caps;
mod cli;
mod commands;
mod exit;
mod publish;
mod release;
mod serve;
mod view;

use std::process::ExitCode;

use clap::Parser;
use tracing_subscriber::EnvFilter;

use crate::cli::Cli;

fn main() -> ExitCode {
    // `macbox serve` reads MACBOXD_TOKEN and removes it from the environment here, while the
    // process is still single-threaded, so builds it runs never inherit the token.
    // (Any `serve` argument triggers it; scrubbing the variable is harmless for other commands.)
    if std::env::args_os().skip(1).any(|a| a == "serve") {
        serve::preload_tokens();
    }
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt.block_on(async_main()),
        Err(e) => {
            eprintln!("error: cannot start the async runtime: {e}");
            exit::exit(exit::ERROR)
        }
    }
}

async fn async_main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            // --help / --version print to stdout and exit 0; real usage errors exit 2.
            let _ = e.print();
            return exit::exit(if e.use_stderr() {
                exit::USAGE
            } else {
                exit::OK
            });
        }
    };
    // Long-running servers log their lifecycle (listening, shutdown) by default.
    let server = matches!(cli.command, cli::Command::Serve(_) | cli::Command::View(_));
    init_logging(cli.verbose, server);
    let json = cli.json;
    match commands::run(cli).await {
        Ok(out) => {
            if let Err(e) = out.print(json) {
                eprintln!("error: cannot write output: {e}");
                return exit::exit(exit::ERROR);
            }
            exit::exit(out.code)
        }
        Err(err) => {
            report(&err, json);
            exit::exit(exit::code(&err))
        }
    }
}

/// Logs always go to stderr. `RUST_LOG` wins over `-v`. `server` raises the default to info.
fn init_logging(verbose: u8, server: bool) {
    let default = match verbose {
        0 if server => "info",
        0 => "warn",
        1 => "info",
        2 => "debug",
        _ => "trace",
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        // No ANSI colors unless stderr is a terminal: MCP hosts and `2>file` capture it.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_target(false)
        .try_init();
}

/// Print an error and its hint to stderr (as one JSON object with `--json`).
fn report(err: &anyhow::Error, json: bool) {
    let code = exit::code(err);
    let hint = exit::hint(err);
    if json {
        let v = serde_json::json!({
            "ok": false,
            "error": format!("{err:#}"),
            "kind": exit::kind(err),
            "hint": hint,
            "exit_code": code,
        });
        eprintln!("{v}");
    } else {
        eprintln!("error: {err:#}");
        eprintln!("hint: {hint}");
    }
}
