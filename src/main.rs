mod config;
mod error;
mod llm;
mod models;
mod routes;
mod store;

use std::net::SocketAddr;
use tower_http::{services::ServeDir, trace::TraceLayer};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    // Load .env first so all configuration and logging setup can use its values.
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    // Stop startup clearly if required settings (such as GEMINI_API_KEY) are missing.
    let config = match config::Config::from_env() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Failed to load configuration: {}", err);
            std::process::exit(1);
        }
    };

    // Store owns saved conversations; LlmClient owns Gemini HTTP settings.
    // Both are shared by the API handlers through AppState.
    let store = store::Store::load(&config.data_file.clone()).await;
    let llm = llm::LlmClient::new(config.clone());
    let state = routes::AppState { store, llm };

    // Static files are a fallback, so unknown routes can still serve the web UI.
    let app = routes::router(state)
        .fallback_service(ServeDir::new("./static"))
        .layer(TraceLayer::new_for_http());

    // Bind explicitly to localhost; this server is not exposed externally by default.
    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("Could not bind to port, is something else using it?");

    tracing::info!("Chatbot is running at http://{}", addr);

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("Server shutdown unexpectedly");
}

async fn shutdown_signal() {
    tokio::signal::ctrl_c()
        .await
        .expect("Failed to receive shutdown signal");
    tracing::info!("Shutting down server");
}
