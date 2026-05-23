use std::sync::Arc;

use a2::{Client, DefaultNotificationBuilder, NotificationBuilder, NotificationOptions, PushType};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE;
use serde::Deserialize;

pub struct AppState {
    pub production: Arc<Client>,
    pub sandbox: Arc<Client>,
    pub topic: String,
}

#[derive(Deserialize)]
pub struct PushQuery {
    sandbox: Option<String>,
}

pub async fn health() -> StatusCode {
    StatusCode::OK
}

pub async fn push(
    State(state): State<Arc<AppState>>,
    Path((device_token, id)): Path<(String, String)>,
    Query(query): Query<PushQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let Some(encoding) = headers
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
    else {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE;
    };

    let (encoding, salt, dh_key) = match encoding {
        "aes128gcm" => (encoding.to_owned(), None, None),
        "aesgcm" => {
            let salt = headers
                .get("encryption")
                .and_then(|v| v.to_str().ok())
                .map(|enc| enc.rsplit("salt=").next().unwrap_or(enc).to_owned());
            let dh_key = headers
                .get("crypto-key")
                .and_then(|v| v.to_str().ok())
                .map(|ck| {
                    let after_dh = ck.rsplit("dh=").next().unwrap_or(ck);
                    after_dh.split(';').next().unwrap_or(after_dh).to_owned()
                });
            (encoding.to_owned(), salt, dh_key)
        }
        _ => return StatusCode::UNSUPPORTED_MEDIA_TYPE,
    };

    let encrypted = URL_SAFE.encode(&body);

    let client = if query.sandbox.as_deref() == Some("true") {
        state.sandbox.clone()
    } else {
        state.production.clone()
    };
    let topic = state.topic.clone();

    tokio::spawn(async move {
        let mut payload = DefaultNotificationBuilder::new()
            .set_loc_key("apns-default-message")
            .set_mutable_content()
            .build(
                &device_token,
                NotificationOptions {
                    apns_topic: Some(&topic),
                    apns_push_type: Some(PushType::Alert),
                    ..Default::default()
                },
            );

        let _ = payload.add_custom_data("e", &encoding);
        let _ = payload.add_custom_data("i", &id);
        let _ = payload.add_custom_data("m", &encrypted);
        if let Some(salt) = salt.as_deref() {
            let _ = payload.add_custom_data("s", &salt);
        }
        if let Some(dh_key) = dh_key.as_deref() {
            let _ = payload.add_custom_data("k", &dh_key);
        }

        match client.send(payload).await {
            Ok(response) => {
                tracing::debug!(?response, "APNS accepted notification");
            }
            Err(error) => {
                tracing::warn!(%error, "APNS send failed");
            }
        }
    });

    StatusCode::ACCEPTED
}
