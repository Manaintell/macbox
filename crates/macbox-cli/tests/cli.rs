//! Binary-level tests for `macbox`. Every test runs hermetically: a temp cwd and HOME, and no
//! MACBOX_* / OSXCROSS_ROOT overrides leaking in from the developer's shell. None of them touch
//! a real simulator, VM or Apple tool.

use assert_cmd::Command;
use predicates::prelude::*;

fn macbox(dir: &std::path::Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_macbox"));
    c.current_dir(dir)
        .env("HOME", dir)
        .env_remove("MACBOX_CONFIG")
        .env_remove("MACBOX_BACKEND")
        .env_remove("MACBOX_REMOTE_HOST")
        .env_remove("MACBOX_VPHONE_CPUS")
        .env_remove("MACBOX_VPHONE_MEMORY_MB")
        .env_remove("OSXCROSS_ROOT")
        .env_remove("MACBOX_AXCLI")
        .env_remove("MACBOX_HOST_URL")
        .env_remove("MACBOX_HOST_TOKEN")
        .env_remove("MACBOX_HOST_UDID")
        .env_remove("RUST_LOG")
        .timeout(std::time::Duration::from_secs(120));
    c
}

#[test]
fn help_lists_subcommands() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path())
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("tap-element").and(predicate::str::contains("--backend")));
}

#[test]
fn usage_error_exits_2() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path()).args(["tap", "1"]).assert().code(2);
    macbox(dir.path())
        .args(["--backend", "android", "status"])
        .assert()
        .code(2);
}

#[test]
fn doctor_json_shape() {
    let dir = tempfile::tempdir().unwrap();
    // Empty PATH: every probe fails fast without running any real tool.
    let out = macbox(dir.path())
        .env("PATH", dir.path())
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let ok = v["ok"].as_bool().expect("ok is bool");
    let checks = v["checks"].as_array().expect("checks array");
    assert!(!checks.is_empty());
    for c in checks {
        assert!(
            c["name"].is_string()
                && c["ok"].is_boolean()
                && c["detail"].is_string()
                && c["hint"].is_string()
        );
    }
    assert_eq!(out.status.code(), Some(if ok { 0 } else { 1 }));
    assert!(!ok, "xtool cannot be found on an empty PATH");
}

#[test]
fn sim_tap_is_unsupported_exit_3() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path())
        .args(["--backend", "sim", "tap", "10", "20"])
        .assert()
        .code(3)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("unsupported").and(predicate::str::contains("hint:")));
}

#[test]
fn backend_from_env_and_json_error() {
    let dir = tempfile::tempdir().unwrap();
    let out = macbox(dir.path())
        .env("MACBOX_BACKEND", "sim")
        .args(["--json", "tap", "1", "2"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(out.stdout.is_empty());
    let v: serde_json::Value = serde_json::from_slice(&out.stderr).expect("stderr is a JSON error");
    assert_eq!(v["kind"], "unsupported");
    assert_eq!(v["exit_code"], 3);
}

#[test]
fn snapshot_on_sim_is_unsupported() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path())
        .args(["--backend", "sim", "snapshot", "save", "x"])
        .assert()
        .code(3);
}

#[test]
fn config_init_then_show() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path())
        .args(["config", "init"])
        .assert()
        .success();
    assert!(dir.path().join("macbox.toml").is_file());
    macbox(dir.path())
        .args(["config", "init"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("--force"));
    macbox(dir.path())
        .args(["config", "init", "--force"])
        .assert()
        .success();

    std::fs::write(dir.path().join("macbox.toml"), "[vphone]\ncpus = 7\n").unwrap();
    let out = macbox(dir.path())
        .args(["config", "show", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["vphone"]["cpus"], 7);
}

#[test]
fn config_init_respects_global_config_path() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path())
        .args(["--config", "conf/m.toml", "config", "init"])
        .assert()
        .success();
    assert!(dir.path().join("conf/m.toml").is_file());
}

#[test]
fn bad_config_is_error_1() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("bad.toml"), "[vphone]\nbogus = 1\n").unwrap();
    macbox(dir.path())
        .args(["--config", "bad.toml", "config", "show"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("configuration error"));
}

#[test]
fn sign_without_rcodesign_exits_4() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("tool"), b"not really mach-o").unwrap();
    macbox(dir.path())
        .env("PATH", dir.path())
        .args(["sign", "tool"])
        .assert()
        .code(4)
        .stderr(predicate::str::contains("rcodesign").and(predicate::str::contains("doctor")));
}

#[test]
fn sim_ssh_without_host_is_config_error() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path())
        .args(["--backend", "sim-ssh", "status"])
        .assert()
        .code(1);
}

/// `macbox mcp` speaks clean newline-delimited JSON-RPC on stdout (logs stay on stderr).
#[cfg(feature = "mcp")]
#[test]
fn mcp_stdio_handshake_and_tools_list() {
    let dir = tempfile::tempdir().unwrap();
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        "\n",
    );
    // -vv makes sure logging is on, so a stdout leak would break the parse below.
    let out = macbox(dir.path())
        .args(["--backend", "sim", "-vv", "mcp"])
        .write_stdin(input)
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let msgs: Vec<serde_json::Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            serde_json::from_str(l).unwrap_or_else(|e| panic!("non-JSON on stdout: {l:?}: {e}"))
        })
        .collect();
    let list = msgs
        .iter()
        .find(|m| m["id"] == 2)
        .unwrap_or_else(|| panic!("no tools/list reply in {stdout}"));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"tap"), "{names:?}");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn doctor_json_has_capabilities() {
    let dir = tempfile::tempdir().unwrap();
    let out = macbox(dir.path())
        .env("PATH", dir.path())
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let caps = &v["capabilities"];
    assert!(caps["host"]["cpus"].as_u64().unwrap() >= 1, "{v}");
    assert!(caps["accel"]["resolved"].is_string(), "{v}");
    assert!(caps["recommendation"]["memory_mb"].is_u64(), "{v}");
    // Text mode prints the section too.
    macbox(dir.path())
        .env("PATH", dir.path())
        .arg("doctor")
        .assert()
        .stdout(predicate::str::contains("capabilities (vphone host):"));
}

#[test]
fn electron_one_shot_device_commands_exit_3() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path())
        .args(["--backend", "electron", "tap", "1", "2"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("macbox --backend electron mcp"));
    macbox(dir.path())
        .args(["--backend", "electron", "--json", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"backend\": \"electron\""));
}

#[test]
fn bench_compare_needs_valid_reports() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("bad.json"), "[]").unwrap();
    macbox(dir.path())
        .args(["bench", "--compare", "bad.json"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("not a macbox bench report"));
    macbox(dir.path())
        .args(["bench", "--runs", "0", "--backend", "sim"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("--runs"));
}

#[test]
fn view_refuses_public_address_without_flag() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path())
        .args(["--backend", "sim", "view", "--listen", "0.0.0.0:0"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("--allow-remote"));
}

#[test]
fn help_lists_new_subcommands() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path()).arg("--help").assert().success().stdout(
        predicate::str::contains("bench")
            .and(predicate::str::contains("view"))
            .and(predicate::str::contains("serve")),
    );
    macbox(dir.path())
        .args(["bench", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--scenario").and(predicate::str::contains("--compare")));
}

#[test]
fn help_lists_release_and_machost() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path()).arg("--help").assert().success().stdout(
        predicate::str::contains("release")
            .and(predicate::str::contains("machost"))
            .and(predicate::str::contains("--host-url")),
    );
    macbox(dir.path())
        .args(["release", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("--scheme").and(predicate::str::contains("--export-method")),
        );
}

#[test]
fn machost_without_url_or_token_is_config_error() {
    let dir = tempfile::tempdir().unwrap();
    macbox(dir.path())
        .args(["--backend", "machost", "status"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("--host-url"));
    macbox(dir.path())
        .args([
            "--backend",
            "machost",
            "--host-url",
            "http://127.0.0.1:9",
            "status",
        ])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("MACBOX_HOST_TOKEN"));
    macbox(dir.path())
        .args([
            "--host-url",
            "http://127.0.0.1:9",
            "release",
            "--scheme",
            "A",
        ])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("MACBOX_HOST_TOKEN"));
}

#[test]
fn sim_tap_names_the_accessibility_cli_helper() {
    let dir = tempfile::tempdir().unwrap();
    // System dirs only: the helper probe runs `sh` but cannot find accessibility-cli.
    macbox(dir.path())
        .env("PATH", "/usr/bin:/bin")
        .args(["--backend", "sim", "tap", "1", "1"])
        .assert()
        .code(3)
        .stderr(
            predicate::str::contains("accessibility-cli")
                .and(predicate::str::contains("MACBOX_AXCLI"))
                .and(predicate::str::contains(
                    "bf169cfc76e3ef0d1ea7a0d9875db0bfeb42475f",
                )),
        );
}
