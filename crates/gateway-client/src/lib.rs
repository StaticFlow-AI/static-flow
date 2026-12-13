//! Shared, streaming transport for the public and admin gateway endpoints.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::{
    body::{Body, Bytes},
    http::{header, HeaderMap, HeaderValue, Method, Uri},
    response::Response,
};

const DEFAULT_LLM_ACCESS_ADMIN_PROXY_BASE_URL: &str = "http://127.0.0.1:19182";
const LLM_ACCESS_ADMIN_PROXY_BASE_ENV: &str = "STATICFLOW_LLM_ACCESS_ADMIN_BASE";
const LLM_ACCESS_ADMIN_PROXY_TOKEN_ENV: &str = "STATICFLOW_LLM_ACCESS_ADMIN_TOKEN";

/// One shared HTTP connection pool for a configured gateway origin.
#[derive(Clone)]
pub struct LlmAccessAdminProxyState {
    client: reqwest::Client,
    base_url: reqwest::Url,
    admin_token: Option<HeaderValue>,
}

impl LlmAccessAdminProxyState {
    /// Load the upstream origin and optional admin token at startup.
    pub fn from_env() -> Result<Arc<Self>> {
        let base_url = std::env::var(LLM_ACCESS_ADMIN_PROXY_BASE_ENV)
            .ok()
            .map(|value| value.trim().trim_end_matches('/').to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_LLM_ACCESS_ADMIN_PROXY_BASE_URL.to_string());
        let base_url = reqwest::Url::parse(&base_url)
            .with_context(|| format!("invalid {LLM_ACCESS_ADMIN_PROXY_BASE_ENV}"))?;
        let admin_token = std::env::var(LLM_ACCESS_ADMIN_PROXY_TOKEN_ENV)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .map(|value| {
                HeaderValue::from_str(&value)
                    .with_context(|| format!("invalid {LLM_ACCESS_ADMIN_PROXY_TOKEN_ENV}"))
            })
            .transpose()?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(10))
            .read_timeout(std::time::Duration::from_secs(300))
            .build()?;
        tracing::info!(
            host = base_url.host_str(),
            admin_token_configured = admin_token.is_some(),
            "llm-access admin proxy initialized"
        );
        Ok(Arc::new(Self {
            client,
            base_url,
            admin_token,
        }))
    }


    /// Forward a user request. Only the caller's API authentication is
    /// propagated.
    pub async fn public(
        &self,
        method: Method,
        uri: &Uri,
        headers: &HeaderMap,
        body: Bytes,
    ) -> Result<Response> {
        self.forward(method, uri, headers, body, Scope::Public)
            .await
    }

    /// Forward an admin request after the HTTP handler has checked local
    /// access.
    pub async fn admin(
        &self,
        method: Method,
        uri: &Uri,
        headers: &HeaderMap,
        body: Bytes,
    ) -> Result<Response> {
        self.forward(method, uri, headers, body, Scope::Admin).await
    }

    async fn forward(
        &self,
        method: Method,
        uri: &Uri,
        headers: &HeaderMap,
        body: Bytes,
        scope: Scope,
    ) -> Result<Response> {
        let mut url = self.base_url.clone();
        let path = uri
            .path()
            .strip_prefix("/static_flow/")
            .unwrap_or(uri.path());
        url.set_path(path);
        url.set_query(uri.query());
        let valid_path = match scope {
            Scope::Admin => url.path().starts_with("/admin/"),
            Scope::Public => url.path().starts_with("/api/") || url.path() == "/v1/responses",
        };
        anyhow::ensure!(valid_path, "unrecognized gateway route");

        let mut request = self.client.request(method, url);
        for name in ["content-type", "accept", "x-request-id", "x-trace-id"] {
            if let Some(value) = headers.get(name) {
                request = request.header(name, value);
            }
        }
        match scope {
            Scope::Admin => {
                if let Some(value) = self
                    .admin_token
                    .as_ref()
                    .or_else(|| headers.get("x-admin-token"))
                {
                    request = request.header("x-admin-token", value);
                }
            },
            Scope::Public => {
                // The gateway builds client-facing URLs from the incoming
                // origin. Keep the transport Host on the configured upstream.
                if let Some(authority) = public_authority(uri, headers) {
                    request = request.header("x-forwarded-host", authority);
                    let scheme = headers
                        .get("x-forwarded-proto")
                        .and_then(|value| value.to_str().ok())
                        .or_else(|| uri.scheme_str());
                    if let Some(scheme @ ("http" | "https")) = scheme {
                        request = request.header("x-forwarded-proto", scheme);
                    }
                }
                for name in [
                    "authorization",
                    "x-api-key",
                    "anthropic-version",
                    "anthropic-beta",
                    "session-id",
                    "openai-beta",
                ] {
                    if let Some(value) = headers.get(name) {
                        request = request.header(name, value);
                    }
                }
            },
        }
        if !body.is_empty() {
            request = request.body(body);
        }
        let upstream = request
            .send()
            .await
            .map_err(reqwest::Error::without_url)
            .context("gateway request failed")?;
        let mut response = Response::builder().status(upstream.status());
        for name in [
            header::CONTENT_TYPE,
            header::CACHE_CONTROL,
            header::CONTENT_DISPOSITION,
            header::RETRY_AFTER,
            header::WWW_AUTHENTICATE,
            header::HeaderName::from_static("x-request-id"),
            header::HeaderName::from_static("x-accel-buffering"),
        ] {
            if let Some(value) = upstream.headers().get(&name) {
                response = response.header(name, value);
            }
        }
        // Dropping this body cancels the upstream read, including open SSE
        // sessions.
        response
            .body(Body::from_stream(upstream.bytes_stream()))
            .context("gateway response failed")
    }
}

fn public_authority<'a>(uri: &'a Uri, headers: &'a HeaderMap) -> Option<&'a str> {
    let host = uri
        .authority()
        .map(|authority| authority.as_str())
        .or_else(|| headers.get(header::HOST)?.to_str().ok())?;
    let authority = host.parse::<axum::http::uri::Authority>().ok()?;
    (!authority.host().is_empty() && !host.contains('@')).then_some(host)
}

#[derive(Clone, Copy)]
enum Scope {
    Public,
    Admin,
}

#[cfg(test)]
mod tests {
    use axum::{body::to_bytes, http::StatusCode, routing::post, Router};
    use futures::{stream, StreamExt};
    use serde_json::json;

    use super::*;

    fn proxy(base: &str) -> LlmAccessAdminProxyState {
        LlmAccessAdminProxyState {
            client: reqwest::Client::new(),
            base_url: reqwest::Url::parse(base).expect("test base"),
            admin_token: Some(HeaderValue::from_static("upstream-secret")),
        }
    }

    #[tokio::test]
    async fn public_stream_delivers_the_first_event_before_eof() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let client = proxy(&format!("http://{}", listener.local_addr().expect("bound address")));
        let app = Router::new().route(
            "/v1/responses",
            post(|headers: HeaderMap| async move {
                assert_eq!(headers[header::AUTHORIZATION], "Bearer example");
                assert!(!headers.contains_key("x-admin-token"));
                let frames = stream::once(async { Ok::<_, std::io::Error>("data: first\n\n") })
                    .chain(stream::pending());
                ([(header::CONTENT_TYPE, "text/event-stream")], Body::from_stream(frames))
            }),
        );
        let server =
            tokio::spawn(async move { axum::serve(listener, app).await.expect("test service") });
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer example"));
        headers.insert("x-admin-token", HeaderValue::from_static("not-forwarded"));
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            let res = client
                .public(Method::POST, &Uri::from_static("/v1/responses"), &headers, Bytes::new())
                .await
                .expect("forward");
            assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
            let chunk = res
                .into_body()
                .into_data_stream()
                .next()
                .await
                .expect("first chunk")
                .expect("data");
            assert_eq!(chunk.as_ref(), b"data: first\n\n");
        })
        .await
        .expect("the client must stream");
        server.abort();
    }

    #[tokio::test]
    async fn gateway_metadata_preserves_public_origin_and_scopes_admin_headers() {
        let upstream = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/admin/llm-gateway/usage/metrics"))
            .and(wiremock::matchers::query_param("window", "15m"))
            .and(wiremock::matchers::header("x-admin-token", "upstream-secret"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .insert_header("content-type", "application/json")
                    .set_body_json(json!({"ok": true})),
            )
            .mount(&upstream)
            .await;

        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/api/llm-gateway/public-page"))
            .and(wiremock::matchers::header("x-forwarded-host", "site.example:8443"))
            .and(wiremock::matchers::header("x-forwarded-proto", "https"))
            .respond_with(wiremock::ResponseTemplate::new(200))
            .expect(1)
            .mount(&upstream)
            .await;
        let client = proxy(&upstream.uri());
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("site.example:8443"));
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        let page = client
            .public(
                Method::GET,
                &Uri::from_static("/api/llm-gateway/public-page"),
                &headers,
                Bytes::new(),
            )
            .await
            .expect("public metadata");
        assert_eq!(page.status(), StatusCode::OK);
        let response = client
            .admin(
                Method::GET,
                &Uri::from_static("/static_flow/admin/llm-gateway/usage/metrics?window=15m"),
                &headers,
                Bytes::new(),
            )
            .await
            .expect("forward");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE),
            Some(&header::HeaderValue::from_static("application/json"))
        );
        let body = to_bytes(response.into_body(), 1024)
            .await
            .expect("body bytes");
        assert_eq!(body.as_ref(), br#"{"ok":true}"#);
        let calls = upstream.received_requests().await.expect("recorded calls");
        assert!(!calls[0].headers.contains_key("x-admin-token"));
        assert!(!calls[1].headers.contains_key("x-forwarded-host"));
    }
}
