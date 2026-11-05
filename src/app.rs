use crate::{
    config::Config,
    protocol::DeviceState,
    serial_actor,
    ws::{self, WsContext},
};
use axum::{
    extract::{State, WebSocketUpgrade},
    http::{header, StatusCode},
    response::{Html, IntoResponse},
    routing::get,
    Json, Router,
};
use serde_json::json;
use std::{future::Future, sync::Arc};
use tokio::sync::RwLock;
use tracing::info;

#[derive(Clone)]
struct AppState {
    ws: WsContext,
}

pub async fn run<F>(config: Config, shutdown: F) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
where
    F: Future<Output = ()> + Send + 'static,
{
    let state = Arc::new(RwLock::new(DeviceState::new(
        config.serial_path.clone(),
        config.baud,
    )));
    let serial = serial_actor::spawn(config.clone(), state.clone());

    // Live RX poll: keeps S-meter / squelch / mode moving even when the receiver does not
    // push LC events. Queued like any other command, so user commands are never starved.
    {
        let serial = serial.clone();
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_millis(700));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let ready = {
                    let s = state.read().await;
                    s.serial_connected && s.device_responsive
                };
                // Yield the serial line: skip while any user operation is queued/running
                // or finished within the last 1.5 s.
                if ready && !serial.user_busy(std::time::Duration::from_millis(1500)) {
                    let _ = serial.execute_poll("RX").await;
                }
            }
        });
    }

    let app_state = AppState {
        ws: WsContext {
            serial,
            state,
            allow_raw: config.allow_raw,
            ws_token: config.ws_token.clone(),
        },
    };

    let app = Router::new()
        .route("/", get(index))
        .route("/ws", get(ws_upgrade))
        .route("/healthz", get(healthz))
        .route("/favicon.ico", get(favicon))
        .with_state(app_state);

    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    info!(
        bind = %config.bind,
        configured_serial = %config.serial_path,
        config = %config.config_path.display(),
        os = std::env::consts::OS,
        "AOR DV web bridge listening; serial connection is manual from Web GUI"
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}

async fn index() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store, no-cache, must-revalidate")],
        Html(include_str!("../static/index.html")),
    )
}

async fn ws_upgrade(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| ws::handle_socket(socket, state.ws))
}

async fn healthz(State(state): State<AppState>) -> impl IntoResponse {
    let device = state.ws.state.read().await.clone();
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "platform": std::env::consts::OS,
            "serial_connected": device.serial_connected,
            "device": device
        })),
    )
}

async fn favicon() -> impl IntoResponse {
    (
        StatusCode::NO_CONTENT,
        [(header::CACHE_CONTROL, "public, max-age=86400")],
    )
}
