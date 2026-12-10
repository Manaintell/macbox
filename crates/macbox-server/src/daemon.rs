//! Running macboxd: bind, serve until a shutdown signal, drain, stop every session.
//!
//! Shared by the `macboxd` binary and `macbox serve` (macbox-cli), so both behave the same.
//! Nothing here initializes tracing; the caller owns the subscriber.

use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;

use crate::{App, ServerConfig, TokenStore};

/// What [`bind`] and [`Daemon::serve`] need.
#[derive(Clone)]
pub struct DaemonOptions {
    /// Server configuration (listen address, data dir, limits, `[macbox]` session defaults).
    pub config: ServerConfig,
    /// API tokens. Empty is refused by [`App`] unless `insecure_dev`.
    pub tokens: TokenStore,
    /// Accept every request as owner `insecure-dev` when there are no tokens.
    pub insecure_dev: bool,
}

impl std::fmt::Debug for DaemonOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DaemonOptions")
            .field("listen", &self.config.listen)
            .field("data_dir", &self.config.data_dir)
            .field("tokens", &self.tokens.len())
            .field("insecure_dev", &self.insecure_dev)
            .finish()
    }
}

/// A bound, not yet serving daemon. [`Daemon::local_addr`] is the real address (useful with
/// port 0).
pub struct Daemon {
    app: Arc<App>,
    listener: tokio::net::TcpListener,
    grace: Duration,
}

impl std::fmt::Debug for Daemon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Daemon")
            .field("addr", &self.listener.local_addr().ok())
            .field("grace", &self.grace)
            .finish_non_exhaustive()
    }
}

/// Build the [`App`] and bind `config.listen`.
///
/// # Errors
///
/// Invalid configuration, no tokens without `insecure_dev`, or the address cannot be bound.
pub async fn bind(opts: DaemonOptions) -> anyhow::Result<Daemon> {
    if opts.tokens.is_empty() && opts.insecure_dev {
        tracing::warn!("running with --insecure-dev and no tokens: every request is accepted");
    }
    let grace = Duration::from_secs(opts.config.limits.shutdown_grace_secs);
    let listen = opts.config.listen;
    let tokens = opts.tokens.len();
    let app = Arc::new(
        App::builder(opts.config, opts.tokens)
            .insecure_dev(opts.insecure_dev)
            .build()?,
    );
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    tracing::info!(addr = %listener.local_addr()?, tokens, "macboxd listening");
    Ok(Daemon {
        app,
        listener,
        grace,
    })
}

impl Daemon {
    /// The address actually bound.
    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// The application (sessions, builds) behind the listener.
    pub fn app(&self) -> &Arc<App> {
        &self.app
    }

    /// Serve until `shutdown` resolves (or the HTTP server fails), then stop accepting, wait
    /// up to `limits.shutdown_grace_secs` for open connections, and shut every session down.
    ///
    /// # Errors
    ///
    /// The HTTP server failed or its task panicked.
    pub async fn serve<F>(self, shutdown: F) -> anyhow::Result<()>
    where
        F: Future<Output = ()> + Send,
    {
        let Daemon {
            app,
            listener,
            grace,
        } = self;
        app.start_reaper();
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
        let server = axum::serve(listener, app.router()).with_graceful_shutdown(async {
            let _ = stop_rx.await;
        });
        let mut server_task = tokio::spawn(async move { server.await });

        let early = tokio::select! {
            _ = shutdown => None,
            r = &mut server_task => Some(r),
        };
        let result = match early {
            Some(r) => {
                tracing::error!("HTTP server stopped unexpectedly");
                r.context("server task panicked")?
                    .context("HTTP server failed")
            }
            None => {
                app.begin_shutdown();
                let _ = stop_tx.send(());
                match tokio::time::timeout(grace, &mut server_task).await {
                    Ok(r) => r
                        .context("server task panicked")?
                        .context("HTTP server failed"),
                    Err(_) => {
                        tracing::warn!(
                            grace_secs = grace.as_secs(),
                            "connections still open after grace period; closing them"
                        );
                        server_task.abort();
                        Ok(())
                    }
                }
            }
        };
        app.shutdown().await;
        tracing::info!("macboxd stopped");
        result
    }
}

/// Resolves on Ctrl-C or (unix) SIGTERM.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => tracing::info!("received ctrl-c"),
        _ = term => tracing::info!("received SIGTERM"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(insecure_dev: bool) -> DaemonOptions {
        let dir = tempfile::tempdir().unwrap().keep();
        let config = ServerConfig {
            listen: "127.0.0.1:0".parse().unwrap(),
            data_dir: dir,
            ..ServerConfig::default()
        };
        DaemonOptions {
            config,
            tokens: TokenStore::default(),
            insecure_dev,
        }
    }

    #[tokio::test]
    async fn refuses_no_tokens_without_insecure_dev() {
        assert!(bind(opts(false)).await.is_err());
    }

    #[tokio::test]
    async fn binds_serves_healthz_and_stops() {
        let d = bind(opts(true)).await.unwrap();
        let addr = d.local_addr().unwrap();
        assert_ne!(addr.port(), 0);
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(d.serve(async {
            let _ = rx.await;
        }));
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        s.write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut buf = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut buf))
            .await
            .unwrap()
            .unwrap();
        let text = String::from_utf8_lossy(&buf);
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        tx.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(15), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}
