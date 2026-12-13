use axum::{
    body::Bytes,
    extract::{OriginalUri, State},
    http::{HeaderMap, Method, StatusCode},
    response::{Json, Response},
};
pub use static_flow_gateway_client::LlmAccessAdminProxyState;

use crate::{
    handlers::{ensure_admin_access, ErrorResponse},
    state::AppState,
};

type HandlerResult<T> = Result<T, (StatusCode, Json<ErrorResponse>)>;

pub async fn proxy_admin_request(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    body: Bytes,
) -> HandlerResult<Response> {
    ensure_admin_access(&state, &headers)?;

    state
        .llm_access_admin_proxy
        .admin(method, &uri, &headers, body)
        .await
        .map_err(bad_gateway)
}

pub async fn proxy_public_request(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    body: Bytes,
) -> HandlerResult<Response> {
    state
        .llm_access_admin_proxy
        .public(method, &uri, &headers, body)
        .await
        .map_err(bad_gateway)
}

fn bad_gateway(err: anyhow::Error) -> (StatusCode, Json<ErrorResponse>) {
    tracing::warn!(error = %err, "llm-access admin proxy request failed");
    (
        StatusCode::BAD_GATEWAY,
        Json(ErrorResponse {
            error: "gateway request failed".into(),
            code: StatusCode::BAD_GATEWAY.as_u16(),
        }),
    )
}
