//! Serving the API: plainly behind a proxy, or with the service's own TLS
//! (ADR-080), until something asks it to stop.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use crate::AppState;
use crate::tls::{Identity, Peer, TlsListener};

/// Running requests may take this long once the service stops.
const DRAIN: Duration = Duration::from_secs(10);

/// Serves until `stop` ends, then lets running requests finish.
pub async fn run(
    state: Arc<AppState>,
    tcp: tokio::net::TcpListener,
    identity: Option<&Identity>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<(), String> {
    let app = crate::api::router(state);
    let (stopping, stopped) = tokio::sync::oneshot::channel::<()>();
    let stop = async move {
        stop.await;
        let _ = stopping.send(());
    };
    let limit = async {
        if stopped.await.is_err() {
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(DRAIN).await;
    };
    let serving: std::pin::Pin<Box<dyn Future<Output = std::io::Result<()>> + Send>> =
        match identity {
            Some(i) => Box::pin(
                axum::serve(
                    TlsListener::new(tcp, i)?,
                    app.into_make_service_with_connect_info::<Peer>(),
                )
                .with_graceful_shutdown(stop)
                .into_future(),
            ),
            None => Box::pin(
                axum::serve(tcp, app.into_make_service_with_connect_info::<SocketAddr>())
                    .with_graceful_shutdown(stop)
                    .into_future(),
            ),
        };
    tokio::select! {
        r = serving => r.map_err(|e| e.to_string()),
        () = limit => Ok(()),
    }
}

/// Ends on Ctrl+C or, as Docker and systemd ask, SIGTERM.
pub async fn asked_to_stop() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
