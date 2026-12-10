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

use std::io::Write as _;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use macbox_core::{Artifact, DeviceBackend, Error};
use macbox_stream::{StreamConfig, StreamHub};
use serde_json::json;

use crate::cli::ViewArgs;
use crate::commands::{infer_platform_opt, Outcome};

/// Refuse a non-loopback address unless explicitly allowed: `/ws` accepts device input.
pub fn check_listen(addr: SocketAddr, allow_remote: bool) -> Result<(), Error> {
    if addr.ip().is_loopback() || allow_remote {
        if !addr.ip().is_loopback() {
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
         Host are refused) \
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
    check_listen(args.listen, args.allow_remote)?;
    prepare(backend.as_ref(), args).await?;
    let name = backend.name().to_string();
    let hub = Arc::new(StreamHub::new(backend, StreamConfig::default()));
    // No tokens here: refuse cross-site browser requests (any web page could otherwise drive
    // the device through /ws) and, on loopback, DNS-rebound Host names.
    // `--allow-remote` means "reachable through something else" (a proxy or tunnel), whose
    // public Host name is then legitimately not a loopback name.
    let guard = macbox_stream::ViewerGuard {
        loopback_host_only: args.listen.ip().is_loopback() && !args.allow_remote,
    };
    let app = macbox_stream::guarded_router(hub, guard);
    let listener = tokio::net::TcpListener::bind(args.listen)
        .await
        .map_err(|e| {
            anyhow::Error::new(Error::Io(e)).context(format!("cannot listen on {}", args.listen))
        })?;
    let addr = listener.local_addr().map_err(Error::Io)?;
    let url = format!("http://{addr}/");
    {
        // Printed now (the command only returns at shutdown), so scripts can read the URL.
        let mut out = std::io::stdout().lock();
        if json_out {
            let _ = writeln!(
                out,
                "{}",
                json!({"url": url, "backend": name, "listen": addr})
            );
        } else {
            let _ = writeln!(out, "viewing {name} at {url} (Ctrl-C to stop)");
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
        assert!(check_listen(lo, false).is_ok());
        assert!(check_listen(lo6, false).is_ok());
        assert!(matches!(check_listen(any, false), Err(Error::Config(_))));
        assert!(check_listen(any, true).is_ok());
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
