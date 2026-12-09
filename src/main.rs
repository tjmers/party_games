use std::path::PathBuf;

use axum::Router;
use party_games::{AppState, app, db, games::imposter};
use tower_http::services::{ServeDir, ServeFile};
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::registry()
        .with(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "party_games=info,tower_http=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let database_url =
        std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite://party_games.db?mode=rwc".into());
    let bind_addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:6767".into());

    let pool = db::connect(&database_url).await?;
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!("listening on {}", listener.local_addr()?);

    let state = AppState::new(pool);
    imposter::timers::resume(&state).await?;
    let router = with_frontend(app(state));
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

/// Serve the built frontend from `STATIC_DIR` (default `frontend/dist`), with
/// `index.html` as the fallback so client-side routes load the app.
fn with_frontend(router: Router) -> Router {
    let dir = PathBuf::from(std::env::var("STATIC_DIR").unwrap_or_else(|_| "frontend/dist".into()));
    let index = dir.join("index.html");
    if !index.is_file() {
        tracing::warn!(
            "no frontend at {}; build it with `cd frontend && npm run build`",
            dir.display()
        );
        return router;
    }
    tracing::info!("serving frontend from {}", dir.display());
    router.fallback_service(ServeDir::new(&dir).fallback(ServeFile::new(index)))
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to listen for ctrl-c");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to listen for SIGTERM")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutting down");
}
