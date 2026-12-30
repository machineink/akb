//! Static bearer-token authentication.
//!
//! Pushes (and, with `--private`, every request) need `Authorization: Bearer <token>` with a
//! configured token, or Basic credentials whose password is one. A refused request gets `401`
//! with `WWW-Authenticate: Bearer realm="<base>/akb/v1/token",service="akb-server"`, so Docker
//! and oras clients exchange their Basic credentials at the token endpoint and retry.

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use serde_json::json;

use crate::errors::{Code, RegistryError};
use crate::state::AppState;

/// The token presented in `Authorization` (Bearer, or the password of Basic).
pub fn presented_token(headers: &HeaderMap) -> Option<String> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, rest) = v.split_once(' ')?;
    match scheme.to_ascii_lowercase().as_str() {
        "bearer" => Some(rest.trim().to_string()),
        "basic" => {
            let raw = base64::engine::general_purpose::STANDARD
                .decode(rest.trim())
                .ok()?;
            let s = String::from_utf8(raw).ok()?;
            s.split_once(':').map(|(_, p)| p.to_string())
        }
        _ => None,
    }
}

/// `true` when the request carries a configured token.
pub fn authorized(state: &AppState, headers: &HeaderMap) -> bool {
    presented_token(headers).is_some_and(|t| state.token_ok(&t))
}

/// The public base URL: `--public-url`, else `http://<Host>`.
pub fn base_url(state: &AppState, headers: &HeaderMap) -> String {
    if let Some(u) = &state.config.public_url {
        return u.trim_end_matches('/').to_string();
    }
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| state.config.listen.to_string());
    format!("http://{host}")
}

/// The `401` registry error with a Bearer challenge.
pub fn challenge(state: &AppState, headers: &HeaderMap, scope: Option<&str>) -> RegistryError {
    let mut c = format!(
        "Bearer realm=\"{}/akb/v1/token\",service=\"akb-server\"",
        base_url(state, headers)
    );
    if let Some(s) = scope {
        c.push_str(&format!(",scope=\"{s}\""));
    }
    RegistryError::new(
        StatusCode::UNAUTHORIZED,
        Code::Unauthorized,
        "authentication required",
    )
    .header(header::WWW_AUTHENTICATE, &c)
}

/// `GET /akb/v1/token`: exchange Basic credentials (password = a configured token) or a
/// Bearer token for a bearer token, as Docker-style token servers do.
pub fn token_endpoint(state: &AppState, headers: &HeaderMap) -> Response {
    match presented_token(headers).filter(|t| state.token_ok(t)) {
        Some(t) => (
            StatusCode::OK,
            axum::Json(json!({"token": t, "access_token": t, "expires_in": 3600})),
        )
            .into_response(),
        None => challenge(state, headers, None).into_response(),
    }
}
