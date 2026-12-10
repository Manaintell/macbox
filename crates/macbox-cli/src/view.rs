//! `macbox view`: serve [`macbox_stream::router`] for the selected backend.
//!
//! The viewer (`GET /`), `/frame`, `/mjpeg` and `/ws` come from macbox-stream; this module only
//! binds, optionally installs/launches an app first, prints the URL and serves until Ctrl-C.
//! There is no authentication: non-loopback addresses need `--allow-remote`. Browser attacks
//! are refused by [`macbox_stream::guarded_router`]: requests with a foreign `Origin` (cross-site
//! WebSocket hijacking) and, on loopback, requests whose `Host` is not a loopback name (DNS
//! rebinding) get 403. `--allow-remote` drops the loopback-Host rule (a proxy or tunnel serves
//! it under another name), but the Origin rule stays: the proxy must forward the browser's
//! `Host` header unchanged (nginx: `proxy_set_header Host $host;`).
//!
//! With `--token` (or `MACBOX_VIEW_TOKEN`) every route needs the token and non-loopback
//! addresses are allowed without `--allow-remote`; `--embed-origins` lists the sites that may
//! put `/embed` in an `<iframe>` (docs/EMBED.md). This uses [`macbox_stream::secured_router`].

use std::io::Write as _;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use macbox_core::{Artifact, DeviceBackend, Error};
use macbox_stream::{StreamConfig, StreamHub};
use serde_json::json;

use crate::cli::ViewArgs;
use crate::commands::{infer_platform_opt, Outcome};

/// `macbox view` options for tokens and iframe embedding (flattened into `ViewArgs`).
#[derive(Debug, Clone, Default, clap::Args)]
pub struct EmbedArgs {
    /// Require this token (16+ URL-safe characters) on every request, as `?token=` or
    /// `Authorization: Bearer`. Allows a non-loopback --listen without --allow-remote.
    #[arg(
        long,
        env = "MACBOX_VIEW_TOKEN",
        hide_env_values = true,
        value_name = "TOKEN"
    )]
    pub token: Option<String>,
    /// A second, view-only token: frames yes, input events refused by the server.
    #[arg(
        long,
        env = "MACBOX_VIEW_ONLY_TOKEN",
        hide_env_values = true,
        value_name = "TOKEN"
    )]
    pub view_token: Option<String>,
    /// Sites allowed to embed `/embed` in an iframe (CSP frame-ancestors) and to open `/ws`:
    /// comma-separated `https://host[:port]`, or `*` for any site (needs --token).
    #[arg(long, value_name = "ORIGINS")]
    pub embed_origins: Option<String>,
}

impl EmbedArgs {
    /// The stream-side configuration; validates tokens and origins.
    pub fn config(&self) -> Result<macbox_stream::EmbedConfig, Error> {
        let origins =
            macbox_stream::EmbedOrigins::parse(self.embed_origins.as_deref().unwrap_or(""))
                .map_err(|e| Error::Config(format!("--embed-origins: {e}")))?;
        let cfg = macbox_stream::EmbedConfig {
            token: self.token.clone().filter(|t| !t.is_empty()),
            view_token: self.view_token.clone().filter(|t| !t.is_empty()),
            origins,
            ..Default::default()
        };
        cfg.validate()
            .map_err(|e| Error::Config(format!("--token/--view-token: {e}")))?;
        if cfg.origins == macbox_stream::EmbedOrigins::Any && !cfg.requires_token() {
            return Err(Error::Config(
                "--embed-origins '*' lets any web site drive the device; it needs --token".into(),
            ));
        }
        Ok(cfg)
    }
}

/// Refuse a non-loopback address unless explicitly allowed or token-protected: `/ws` accepts
/// device input.
pub fn check_listen(addr: SocketAddr, allow_remote: bool, has_token: bool) -> Result<(), Error> {
    if addr.ip().is_loopback() || allow_remote || has_token {
        if !addr.ip().is_loopback() && !has_token {
            tracing::warn!(
                %addr,
                "the viewer has no authentication and accepts device input; anyone who can reach this address controls the device"
            );
        }
        return Ok(());
    }
    Err(Error::Config(format!(
        "refusing to serve the viewer on {addr}: it has no authentication and accepts device input. \
         Use a loopback address (127.0.0.1) or pass --allow-remote behind an authenticating proxy \
         that forwards the original Host header (browser requests whose Origin does not match \
         Host are refused), or set --token \
         (or use `macbox serve`, which has tokens)"
    )))
}

/// Install (`--install`) and launch (`--launch`, or automatically for electron after an
/// install) before serving.
pub async fn prepare(backend: &dyn DeviceBackend, args: &ViewArgs) -> anyhow::Result<()> {
    let electron = backend.name() == "electron";
    if let Some(path) = &args.install {
        let platform = match infer_platform_opt(path) {
            Some(p) => p,
            None => backend.status().await?.platform,
        };
        let art = Artifact {
            path: path.clone(),
            platform,
            bundle_id: None,
            signed: false,
        };
        tracing::info!(path = %path.display(), "installing before view");
        backend.install(&art).await?;
    }
    match (&args.launch, electron && args.install.is_some()) {
        (Some(id), _) => backend.launch(id).await?,
        // The electron backend ignores the bundle id.
        (None, true) => backend.launch("").await?,
        (None, false) => {}
    }
    Ok(())
}

/// Serve the viewer until Ctrl-C / SIGTERM.
pub async fn view(
    backend: Arc<dyn DeviceBackend>,
    args: &ViewArgs,
    json_out: bool,
) -> anyhow::Result<Outcome> {
    let embed = args.embed.config()?;
    let has_token = embed.requires_token();
    check_listen(args.listen, args.allow_remote, has_token)?;
    prepare(backend.as_ref(), args).await?;
    let name = backend.name().to_string();
    let hub = Arc::new(StreamHub::new(backend, StreamConfig::default()));
    // No tokens here: refuse cross-site browser requests (any web page could otherwise drive
    // the device through /ws) and, on loopback, DNS-rebound Host names.
    // `--allow-remote` means "reachable through something else" (a proxy or tunnel), whose
    // public Host name is then legitimately not a loopback name.
    // A token also defeats DNS rebinding (the attacker cannot know it), so with one the
    // loopback-Host rule is dropped and a proxy/tunnel may serve it under any name.
    let guard = macbox_stream::ViewerGuard {
        loopback_host_only: args.listen.ip().is_loopback() && !args.allow_remote && !has_token,
    };
    let app = macbox_stream::secured_router(hub, guard, embed)
        .map_err(|e| Error::Config(format!("viewer: {e}")))?;
    let listener = tokio::net::TcpListener::bind(args.listen)
        .await
        .map_err(|e| {
            anyhow::Error::new(Error::Io(e)).context(format!("cannot listen on {}", args.listen))
        })?;
    let addr = listener.local_addr().map_err(Error::Io)?;
    let url = format!("http://{addr}/");
    // The token itself is never printed.
    let embed_url = if has_token {
        format!("http://{addr}/embed?token=<TOKEN>")
    } else {
        format!("http://{addr}/embed")
    };
    {
        // Printed now (the command only returns at shutdown), so scripts can read the URL.
        let mut out = std::io::stdout().lock();
        if json_out {
            let _ = writeln!(
                out,
                "{}",
                json!({"url": url, "embed_url": embed_url, "backend": name, "listen": addr, "token_required": has_token})
            );
        } else {
            let _ = writeln!(out, "viewing {name} at {url} (Ctrl-C to stop)");
            let _ = writeln!(
                out,
                "embed: <iframe src=\"{embed_url}\" style=\"border:0;width:100%;aspect-ratio:16/10\"></iframe>"
            );
        }
        let _ = out.flush();
    }
    tracing::info!(%addr, backend = %name, "viewer listening");
    serve_until(
        listener,
        app,
        macbox_server::daemon::shutdown_signal(),
        DRAIN_GRACE,
    )
    .await?;
    Ok(Outcome::silent())
}

/// How long open viewers (`/mjpeg`, `/ws` never end by themselves) may keep the process alive
/// after a shutdown signal.
pub const DRAIN_GRACE: Duration = Duration::from_secs(3);

/// Serve `app` until `shutdown` resolves, then stop accepting and give open connections
/// `grace` to finish before dropping them.
pub async fn serve_until<F>(
    listener: tokio::net::TcpListener,
    app: axum::Router,
    shutdown: F,
    grace: Duration,
) -> anyhow::Result<()>
where
    F: std::future::Future<Output = ()> + Send,
{
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let server = axum::serve(listener, app).with_graceful_shutdown(async {
        let _ = stop_rx.await;
    });
    let mut task = tokio::spawn(async move { server.await });
    tokio::select! {
        _ = shutdown => {}
        r = &mut task => {
            return r
                .map_err(|e| anyhow::anyhow!("viewer server task failed: {e}"))?
                .map_err(|e| Error::Io(e).into());
        }
    }
    let _ = stop_tx.send(());
    match tokio::time::timeout(grace, &mut task).await {
        Ok(r) => r
            .map_err(|e| anyhow::anyhow!("viewer server task failed: {e}"))?
            .map_err(|e| Error::Io(e).into()),
        Err(_) => {
            tracing::info!(
                grace_secs = grace.as_secs(),
                "viewers still connected; closing them"
            );
            task.abort();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_only_unless_allowed() {
        let lo: SocketAddr = "127.0.0.1:7701".parse().unwrap();
        let lo6: SocketAddr = "[::1]:7701".parse().unwrap();
        let any: SocketAddr = "0.0.0.0:7701".parse().unwrap();
        assert!(check_listen(lo, false, false).is_ok());
        assert!(check_listen(lo6, false, false).is_ok());
        assert!(matches!(
            check_listen(any, false, false),
            Err(Error::Config(_))
        ));
        assert!(check_listen(any, true, false).is_ok());
        assert!(check_listen(any, false, true).is_ok());
    }

    #[test]
    fn embed_flags_parse() {
        use clap::Parser as _;
        #[derive(clap::Parser)]
        struct W {
            #[command(flatten)]
            e: EmbedArgs,
        }
        let w = W::try_parse_from([
            "x",
            "--token",
            "0123456789abcdef0123",
            "--view-token",
            "view-0123456789abcdef",
            "--embed-origins",
            "*",
        ])
        .unwrap();
        assert_eq!(w.e.token.as_deref(), Some("0123456789abcdef0123"));
        assert_eq!(w.e.view_token.as_deref(), Some("view-0123456789abcdef"));
        let cfg = w.e.config().unwrap();
        assert_eq!(cfg.origins, macbox_stream::EmbedOrigins::Any);
        let w = W::try_parse_from(["x", "--embed-origins", "https://a.com,https://b.com:8443"])
            .unwrap();
        assert_eq!(
            w.e.config().unwrap().origins,
            macbox_stream::EmbedOrigins::List(vec![
                "https://a.com".into(),
                "https://b.com:8443".into()
            ])
        );
    }

    #[test]
    fn embed_args_validate() {
        let ok = EmbedArgs {
            token: Some("0123456789abcdef0123".into()),
            view_token: None,
            embed_origins: Some("*".into()),
        };
        let cfg = ok.config().unwrap();
        assert!(cfg.requires_token());
        assert_eq!(cfg.origins, macbox_stream::EmbedOrigins::Any);
        // '*' without a token is refused.
        let open = EmbedArgs {
            embed_origins: Some("*".into()),
            ..Default::default()
        };
        assert!(open.config().is_err());
        // A list without a token is fine (trusted sites, loopback).
        let list = EmbedArgs {
            embed_origins: Some("https://a.com,https://b.com".into()),
            ..Default::default()
        };
        assert!(!list.config().unwrap().requires_token());
        for bad in [
            EmbedArgs {
                token: Some("short".into()),
                ..Default::default()
            },
            EmbedArgs {
                embed_origins: Some("https://a.com; script-src *".into()),
                ..Default::default()
            },
        ] {
            assert!(matches!(bad.config(), Err(Error::Config(_))));
        }
    }

    /// Serves a fixed 1x1 PNG-ish frame forever.
    struct Still;

    #[async_trait::async_trait]
    impl DeviceBackend for Still {
        fn name(&self) -> &str {
            "still"
        }
        async fn boot(&self) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn status(&self) -> macbox_core::Result<macbox_core::BackendStatus> {
            Ok(macbox_core::BackendStatus {
                backend: "still".into(),
                platform: macbox_core::Platform::Linux,
                ready: true,
                detail: String::new(),
            })
        }
        async fn install(&self, _a: &Artifact) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn launch(&self, _b: &str) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn terminate(&self, _b: &str) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn screenshot(&self) -> macbox_core::Result<macbox_core::Screenshot> {
            let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            png.extend_from_slice(&[0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0, 0, 1]);
            png.extend_from_slice(&[8, 2, 0, 0, 0]);
            Ok(macbox_core::Screenshot::from_bytes(png))
        }
        async fn tap(&self, _p: macbox_core::Point) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn swipe(&self, _s: macbox_core::Swipe) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn type_text(&self, _t: &str) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn press_button(&self, _b: &str) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn ui_tree(&self) -> macbox_core::Result<macbox_core::UiNode> {
            Ok(macbox_core::UiNode::default())
        }
        async fn logs(
            &self,
            _q: &macbox_core::LogQuery,
        ) -> macbox_core::Result<Vec<macbox_core::LogLine>> {
            Ok(Vec::new())
        }
        async fn shutdown(&self) -> macbox_core::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn shutdown_is_bounded_with_an_open_mjpeg_viewer() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let hub = Arc::new(StreamHub::new(Arc::new(Still), StreamConfig::default()));
        let app = macbox_stream::router(hub);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(serve_until(
            listener,
            app,
            async {
                let _ = rx.await;
            },
            Duration::from_millis(300),
        ));
        // A viewer that never disconnects.
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        c.write_all(b"GET /mjpeg HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let mut buf = [0u8; 256];
        let n = tokio::time::timeout(Duration::from_secs(10), c.read(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 200"));
        tx.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("view shutdown must not wait for open viewers")
            .unwrap()
            .unwrap();
    }
}
