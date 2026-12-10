//! Write or inspect `.xctestconfiguration` files.
//!
//! ```text
//! cargo run -p macbox-xctest --example xctestconfig -- standalone <app-path-in-guest> <out> [uuid]
//! cargo run -p macbox-xctest --example xctestconfig -- default <test-bundle-url> <out> [uuid]
//! cargo run -p macbox-xctest --example xctestconfig -- dump <file>
//! ```

use std::process::ExitCode;

use macbox_xctest::{decode, encode, parse_uuid, random_session_id, XcTestConfiguration};

fn session(arg: Option<&String>) -> Result<[u8; 16], String> {
    match arg {
        Some(s) => parse_uuid(s).map_err(|e| e.to_string()),
        None => random_session_id().map_err(|e| e.to_string()),
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("standalone") if args.len() >= 3 => {
            let cfg = XcTestConfiguration::standalone_wda(&args[1], session(args.get(3))?);
            write(&args[2], &cfg)
        }
        Some("default") if args.len() >= 3 => {
            let cfg = XcTestConfiguration::new(args[1].clone(), session(args.get(3))?);
            write(&args[2], &cfg)
        }
        Some("dump") if args.len() == 2 => {
            let bytes = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
            let cfg = decode(&bytes).map_err(|e| e.to_string())?;
            println!("{cfg:#?}");
            println!("session: {}", cfg.session_identifier_string());
            Ok(())
        }
        _ => Err("usage: xctestconfig standalone <app-path> <out> [uuid] | default <test-bundle-url> <out> [uuid] | dump <file>".into()),
    }
}

fn write(out: &str, cfg: &XcTestConfiguration) -> Result<(), String> {
    let bytes = encode(cfg);
    std::fs::write(out, &bytes).map_err(|e| e.to_string())?;
    eprintln!(
        "wrote {} bytes to {out} (session {})",
        bytes.len(),
        cfg.session_identifier_string()
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
