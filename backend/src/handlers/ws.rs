use axum::extract::{
    Query, State,
    ws::{Message, WebSocket, WebSocketUpgrade},
};
use axum::response::IntoResponse;
use jsonwebtoken::{Algorithm, Validation, decode};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::{
    error::{AppError, AppErrorResponse},
    models::{Claims, TrafficWsEvent, User},
    state::AppState,
};

#[derive(Deserialize)]
pub struct WsAuthQuery {
    token: Option<String>,
    key: Option<String>,
    group: Option<String>,
    group_token: Option<String>,
    traffic_group: Option<String>,
    traffic_group_token: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/ws",
    params(
        ("token" = String, Query, description = "JWT Bearer Token for WebSocket Auth")
    ),
    responses(
        (status = 101, description = "Switching protocols to WebSocket connection"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    tag = "WebSocket"
)]
pub async fn websocket_handler(
    ws: WebSocketUpgrade,
    Query(query): Query<WsAuthQuery>,
    State(state): State<AppState>,
) -> Result<axum::response::Response, AppError> {
    let group_id = match (query.group.as_deref(), query.group_token.as_deref()) {
        (Some(slug), Some(token)) => Some(
            crate::display_groups::resolve_public_group(&state.db, slug, token)
                .await?
                .ok_or_else(|| AppError::unauthorized("Display URL tidak valid"))?
                .id,
        ),
        (None, None) => None,
        _ => {
            return Err(AppError::unauthorized(
                "Parameter display grup tidak lengkap",
            ));
        }
    };
    let traffic_group_id = match (
        query.traffic_group.as_deref(),
        query.traffic_group_token.as_deref(),
    ) {
        (Some(slug), Some(token)) => Some(
            crate::display_groups::resolve_public_group(&state.db, slug, token)
                .await?
                .ok_or_else(|| AppError::unauthorized("URL display traffic tidak valid"))?
                .id,
        ),
        (None, None) => None,
        _ => {
            return Err(AppError::unauthorized(
                "Parameter display traffic tidak lengkap",
            ));
        }
    };
    if group_id.is_some() && traffic_group_id.is_some() {
        return Err(AppError::unauthorized(
            "Pilih display kamera atau display traffic",
        ));
    }

    let jwt_authenticated = if let Some(token) = query.token.as_deref() {
        let mut validation = Validation::default();
        validation.algorithms = vec![Algorithm::EdDSA];

        let token_data = decode::<Claims>(token, &state.jwt.decoding_key, &validation)
            .map_err(|e| AppError::unauthorized(e.to_string()))?;
        let claims = token_data.claims;

        let _user = sqlx::query_as::<_, User>("SELECT * FROM users WHERE username = ?")
            .bind(&claims.sub)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| AppError::internal(e.to_string()))?
            .ok_or(AppError::unauthorized("User not found"))?;
        true
    } else if let Some(key) = query.key.as_deref() {
        if !crate::auth::display::authorize(&state.db, key, "/api/ws", true).await {
            return Err(AppError::unauthorized("Invalid display key"));
        }
        false
    } else if group_id.is_none() && traffic_group_id.is_none() {
        return Err(AppError::unauthorized("Token atau display key diperlukan"));
    } else {
        false
    };

    Ok(ws
        .on_upgrade(move |socket| {
            handle_websocket(
                socket,
                state,
                group_id,
                traffic_group_id,
                (jwt_authenticated && group_id.is_none()) || traffic_group_id.is_some(),
            )
        })
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::traffic_event_is_visible_to_group;
    use crate::models::TrafficWsEvent;
    use chrono::Utc;

    #[test]
    fn traffic_event_is_only_visible_when_camera_belongs_to_group() {
        let event = TrafficWsEvent::Crossing {
            id: 1,
            camera_id: 4,
            occurred_at: Utc::now(),
        };
        assert!(traffic_event_is_visible_to_group(&event, Some(4)));
        assert!(!traffic_event_is_visible_to_group(&event, None));
    }
}

fn traffic_event_is_visible_to_group(
    event: &TrafficWsEvent,
    member_camera_id: Option<i64>,
) -> bool {
    match event {
        TrafficWsEvent::Crossing { camera_id, .. } => member_camera_id == Some(*camera_id),
    }
}

async fn handle_websocket(
    mut socket: WebSocket,
    state: AppState,
    group_id: Option<i64>,
    traffic_group_id: Option<i64>,
    traffic_allowed: bool,
) {
    let traffic_only = traffic_group_id.is_some();
    let mut plate_rx = state.plate_tx.subscribe();
    let mut recent: HashMap<String, Instant> = HashMap::new();
    let mut detection_rx = state.detection_tx.subscribe();
    let mut display_rx = state.display_tx.subscribe();
    let mut traffic_rx = state.traffic_tx.subscribe();

    loop {
        tokio::select! {
            result = plate_rx.recv() => match result {
                Ok(read) => {
                    if traffic_only { continue; }
                    if let Some(group_id) = group_id {
                        let member = sqlx::query_scalar::<_, i64>(
                            "SELECT 1 FROM camera_group_members WHERE group_id = ? AND camera_id = ?",
                        )
                        .bind(group_id)
                        .bind(read.camera_id)
                        .fetch_optional(&state.db)
                        .await
                        .ok()
                        .flatten()
                        .is_some();
                        if !member {
                            continue;
                        }
                        let now = Instant::now();
                        recent.retain(|_, at| now.duration_since(*at) < Duration::from_secs(30));
                        if recent.contains_key(&read.plate) {
                            continue;
                        }
                        recent.insert(read.plate.clone(), now);
                        // Group displays use the correlated display_result stream so a
                        // final read cannot create a second card beside its preview.
                        continue;
                    }
                    let Ok(text) = serde_json::to_string(&read) else { continue };
                    if socket.send(Message::Text(text.into())).await.is_err() { break; }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            },
            result = display_rx.recv() => match result {
                Ok(update) => {
                let camera_id = match &update {
                    crate::models::GroupDisplayUpdate::Preview { camera_id, .. } => Some(*camera_id),
                    crate::models::GroupDisplayUpdate::Result { camera_id, .. } => *camera_id,
                };
                let Some(group_id) = group_id else { continue; };
                let Some(camera_id) = camera_id else { continue; };
                let member = sqlx::query_scalar::<_, i64>(
                    "SELECT 1 FROM camera_group_members WHERE group_id = ? AND camera_id = ?",
                )
                .bind(group_id)
                .bind(camera_id)
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten()
                .is_some();
                if !member { continue; }
                let Ok(text) = serde_json::to_string(&update) else { continue };
                if socket.send(Message::Text(text.into())).await.is_err() { break; }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            },
            result = detection_rx.recv() => match result {
                Ok(update) => {
                    if traffic_only { continue; }
                    let Ok(text) = serde_json::to_string(&serde_json::json!({
                        "type": "detection",
                        "data": update,
                    })) else { continue };
                    if socket.send(Message::Text(text.into())).await.is_err() { break; }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            },
            result = traffic_rx.recv() => match result {
                Ok(event) => {
                    if !traffic_allowed { continue; }
                if let Some(group_id) = traffic_group_id {
                    let camera_id = match &event {
                        TrafficWsEvent::Crossing { camera_id, .. } => *camera_id,
                    };
                    let member_camera_id = sqlx::query_scalar::<_, i64>(
                        "SELECT camera_id FROM camera_group_members WHERE group_id = ? AND camera_id = ?",
                    )
                    .bind(group_id)
                    .bind(camera_id)
                    .fetch_optional(&state.db)
                    .await
                    .ok()
                    .flatten();
                    if !traffic_event_is_visible_to_group(&event, member_camera_id) {
                        continue;
                    }
                }
                    let Ok(text) = serde_json::to_string(&event) else { continue };
                    if socket.send(Message::Text(text.into())).await.is_err() { break; }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            },
        }
    }
}
