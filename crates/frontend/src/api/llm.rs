//! Thin client for the public gateway endpoints.
pub use static_flow_access_contracts::*;

#[cfg(not(feature = "mock"))]
use super::{api_get, api_post, Date, API_BASE};
/// Fetch the read-only public gateway access bundle used by `/llm-access`.
pub async fn fetch_llm_gateway_access(
    signal: web_sys::AbortSignal,
) -> Result<LlmGatewayAccessResponse, String> {
    #[cfg(feature = "mock")]
    {
        let _ = signal;
        Ok(LlmGatewayAccessResponse {
            base_url: "http://localhost:3000/api/llm-gateway/v1".to_string(),
            gateway_path: "/api/llm-gateway/v1".to_string(),
            model_catalog_path: "/api/kiro-gateway/v1/models".to_string(),
            auth_cache_ttl_seconds: 60,
            keys: vec![],
            generated_at: 0,
        })
    }

    #[cfg(not(feature = "mock"))]
    {
        let url = format!("{}/llm-gateway/access?_ts={}", API_BASE, Date::now() as u64);
        let response = api_get(&url)
            .abort_signal(Some(&signal))
            .header("Cache-Control", "no-cache, no-store, max-age=0")
            .header("Pragma", "no-cache")
            .send()
            .await
            .map_err(|e| format!("Network error: {:?}", e))?;
        if !response.ok() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!("Failed: {text}"));
        }
        response
            .json()
            .await
            .map_err(|e| format!("Parse error: {:?}", e))
    }
}

/// Fetch the cached first-paint bundle for `/llm-access`.
pub async fn fetch_llm_gateway_public_page(
    signal: web_sys::AbortSignal,
) -> Result<LlmGatewayPublicPageResponse, String> {
    #[cfg(feature = "mock")]
    {
        let _ = signal;
        Ok(LlmGatewayPublicPageResponse {
            access: LlmGatewayAccessResponse {
                base_url: "http://localhost:3000/api/llm-gateway/v1".to_string(),
                gateway_path: "/api/llm-gateway/v1".to_string(),
                model_catalog_path: "/api/kiro-gateway/v1/models".to_string(),
                auth_cache_ttl_seconds: 60,
                keys: vec![],
                generated_at: 0,
            },
            support_config: LlmGatewaySupportConfigView {
                sponsor_title: "请作者喝杯咖啡".to_string(),
                sponsor_intro: "填写邮箱后，系统会把赞助说明和收款码发给你。".to_string(),
                group_name: "美区词元魔盗团".to_string(),
                qq_group_number: "1092356490".to_string(),
                group_invite_text: "遇到密钥、模型或接入问题都可以进群交流。".to_string(),
                alipay_qr_url: "/api/llm-gateway/support-assets/alipay_qr.png".to_string(),
                wechat_qr_url: "/api/llm-gateway/support-assets/wechat_qr.png".to_string(),
                qq_group_qr_url: Some(
                    "/api/llm-gateway/support-assets/qq_group_qr.png".to_string(),
                ),
                generated_at: 0,
            },
            sponsors: PublicLlmGatewaySponsorsResponse {
                sponsors: vec![],
                generated_at: 0,
            },
            generated_at: 0,
        })
    }

    #[cfg(not(feature = "mock"))]
    {
        let url = format!("{}/llm-gateway/public-page", API_BASE);
        let response = api_get(&url)
            .abort_signal(Some(&signal))
            .send()
            .await
            .map_err(|e| format!("Network error: {:?}", e))?;
        if !response.ok() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!("Failed: {text}"));
        }
        response
            .json()
            .await
            .map_err(|e| format!("Parse error: {:?}", e))
    }
}

pub async fn fetch_public_llm_gateway_usage(
    request: PublicLlmGatewayUsageLookupRequest,
    signal: web_sys::AbortSignal,
) -> Result<PublicLlmGatewayUsageLookupResponse, String> {
    #[cfg(feature = "mock")]
    {
        let _ = signal;
        let _ = request;
        Ok(PublicLlmGatewayUsageLookupResponse {
            key: PublicLlmGatewayUsageKeyView {
                name: "mock-public-key".to_string(),
                provider_type: "kiro".to_string(),
                quota_billable_limit: 10_000,
                usage_input_uncached_tokens: 2_500,
                usage_input_cached_tokens: 800,
                usage_output_tokens: 1_700,
                usage_billable_tokens: 4_200,
                usage_credit_total: 0.0,
                usage_credit_missing_events: 0,
                remaining_billable: 5_800,
                last_used_at: Some(1_775_000_000_000),
            },
            chart_points: (0..24)
                .map(|index| PublicLlmGatewayUsageChartPointView {
                    bucket_start_ms: 1_775_000_000_000 - ((23 - index) as i64 * 3_600_000),
                    tokens: if index % 4 == 0 { 480 } else { 120 + (index as u64 * 13) },
                })
                .collect(),
            total: 2,
            offset: request.offset.unwrap_or(0),
            limit: request.limit.unwrap_or(50),
            has_more: false,
            totals: UsageTotalsView {
                event_count: 2,
                input_uncached_tokens: 730,
                input_cached_tokens: 64,
                output_tokens: 364,
                billable_tokens: 1_094,
                credit_total: 0.0,
                credit_missing_events: 0,
            },
            events: vec![
                PublicLlmGatewayUsageEventView {
                    id: "mock-usage-2".to_string(),
                    key_name: "mock-public-key".to_string(),
                    account_name: Some("default".to_string()),
                    request_method: "POST".to_string(),
                    request_url: "/api/llm-gateway/v1/responses".to_string(),
                    latency_ms: 842,
                    routing_wait_ms: None,
                    upstream_headers_ms: None,
                    post_headers_body_ms: None,
                    request_body_bytes: None,
                    request_body_read_ms: None,
                    request_json_parse_ms: None,
                    pre_handler_ms: None,
                    first_sse_write_ms: None,
                    stream_finish_ms: None,
                    stream_completed_cleanly: None,
                    downstream_disconnect: None,
                    final_event_type: None,
                    bytes_streamed: None,
                    other_latency_ms: None,
                    quota_failover_count: 0,
                    same_account_retry_count: 0,
                    same_account_retry_delay_ms: 0,
                    same_account_retry_reasons: Vec::new(),
                    endpoint: "/responses".to_string(),
                    model: Some("claude-sonnet-4-6".to_string()),
                    status_code: 200,
                    input_uncached_tokens: 420,
                    input_cached_tokens: 0,
                    output_tokens: 156,
                    billable_tokens: 576,
                    usage_missing: false,
                    credit_usage: None,
                    credit_usage_missing: false,
                    client_ip: "203.0.113.8".to_string(),
                    ip_region: "US".to_string(),
                    created_at: 1_775_000_000_000,
                    error_message: None,
                    error_class: None,
                    session_blocked: false,
                    response_image_count: None,
                },
                PublicLlmGatewayUsageEventView {
                    id: "mock-usage-1".to_string(),
                    key_name: "mock-public-key".to_string(),
                    account_name: Some("backup".to_string()),
                    request_method: "POST".to_string(),
                    request_url: "/api/llm-gateway/v1/responses".to_string(),
                    latency_ms: 1_204,
                    routing_wait_ms: None,
                    upstream_headers_ms: None,
                    post_headers_body_ms: None,
                    request_body_bytes: None,
                    request_body_read_ms: None,
                    request_json_parse_ms: None,
                    pre_handler_ms: None,
                    first_sse_write_ms: None,
                    stream_finish_ms: None,
                    stream_completed_cleanly: None,
                    downstream_disconnect: None,
                    final_event_type: None,
                    bytes_streamed: None,
                    other_latency_ms: None,
                    quota_failover_count: 0,
                    same_account_retry_count: 0,
                    same_account_retry_delay_ms: 0,
                    same_account_retry_reasons: Vec::new(),
                    endpoint: "/responses".to_string(),
                    model: Some("claude-sonnet-4-6".to_string()),
                    status_code: 200,
                    input_uncached_tokens: 310,
                    input_cached_tokens: 64,
                    output_tokens: 208,
                    billable_tokens: 518,
                    usage_missing: false,
                    credit_usage: None,
                    credit_usage_missing: false,
                    client_ip: "203.0.113.8".to_string(),
                    ip_region: "US".to_string(),
                    created_at: 1_774_996_400_000,
                    error_message: None,
                    error_class: None,
                    session_blocked: false,
                    response_image_count: None,
                },
            ],
            generated_at: 1_775_000_000_000,
        })
    }

    #[cfg(not(feature = "mock"))]
    {
        let url = format!("{}/llm-gateway/public-usage/query", API_BASE);
        let response = api_post(&url)
            .abort_signal(Some(&signal))
            .header("Cache-Control", "no-cache, no-store, max-age=0")
            .json(&request)
            .map_err(|e| format!("Serialize error: {:?}", e))?
            .send()
            .await
            .map_err(|e| format!("Network error: {:?}", e))?;
        if !response.ok() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!("Failed: {text}"));
        }
        response
            .json()
            .await
            .map_err(|e| format!("Parse error: {:?}", e))
    }
}

/// Submit a public token wish from `/llm-access`.
pub async fn submit_llm_gateway_token_request(
    requested_quota_billable_limit: u64,
    request_reason: &str,
    requester_email: &str,
    frontend_page_url: Option<&str>,
) -> Result<SubmitLlmGatewayTokenRequestResponse, String> {
    #[cfg(feature = "mock")]
    {
        let _ =
            (requested_quota_billable_limit, request_reason, requester_email, frontend_page_url);
        Ok(SubmitLlmGatewayTokenRequestResponse {
            request_id: "mock-llm-wish-1".to_string(),
            status: "pending".to_string(),
        })
    }

    #[cfg(not(feature = "mock"))]
    {
        let url = format!("{}/llm-gateway/token-requests/submit", API_BASE);
        let mut body = serde_json::json!({
            "requested_quota_billable_limit": requested_quota_billable_limit,
            "request_reason": request_reason,
            "requester_email": requester_email,
        });
        if let Some(page_url) = frontend_page_url {
            body["frontend_page_url"] = serde_json::Value::String(page_url.to_string());
        }
        let response = api_post(&url)
            .json(&body)
            .map_err(|e| format!("Serialize error: {:?}", e))?
            .send()
            .await
            .map_err(|e| format!("Network error: {:?}", e))?;
        if !response.ok() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!("Failed: {text}"));
        }
        response
            .json()
            .await
            .map_err(|e| format!("Parse error: {:?}", e))
    }
}

/// Submit a public sponsor request from `/llm-access`.
pub async fn submit_llm_gateway_sponsor_request(
    input: &SubmitLlmGatewaySponsorInput,
) -> Result<SubmitLlmGatewaySponsorRequestResponse, String> {
    #[cfg(feature = "mock")]
    {
        let _ = input;
        Ok(SubmitLlmGatewaySponsorRequestResponse {
            request_id: "mock-llm-sponsor-1".to_string(),
            status: "payment_email_sent".to_string(),
            payment_email_sent: true,
        })
    }

    #[cfg(not(feature = "mock"))]
    {
        let url = format!("{}/llm-gateway/sponsor-requests/submit", API_BASE);
        let mut body = serde_json::json!({
            "requester_email": input.requester_email,
            "sponsor_message": input.sponsor_message,
        });
        if let Some(display_name) = input
            .display_name
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            body["display_name"] = serde_json::Value::String(display_name.trim().to_string());
        }
        if let Some(github_id) = input
            .github_id
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            body["github_id"] = serde_json::Value::String(github_id.trim().to_string());
        }
        if let Some(page_url) = input.frontend_page_url.as_deref() {
            body["frontend_page_url"] = serde_json::Value::String(page_url.to_string());
        }
        let response = api_post(&url)
            .json(&body)
            .map_err(|e| format!("Serialize error: {:?}", e))?
            .send()
            .await
            .map_err(|e| format!("Network error: {:?}", e))?;
        if !response.ok() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!("Failed: {text}"));
        }
        response
            .json()
            .await
            .map_err(|e| format!("Parse error: {:?}", e))
    }
}

pub async fn fetch_kiro_access(signal: web_sys::AbortSignal) -> Result<KiroAccessResponse, String> {
    #[cfg(feature = "mock")]
    {
        let _ = signal;
        Ok(KiroAccessResponse {
            base_url: "http://localhost:3000/api/kiro-gateway".to_string(),
            gateway_path: "/api/kiro-gateway".to_string(),
            auth_cache_ttl_seconds: 60,
            accounts: vec![],
            generated_at: 0,
        })
    }

    #[cfg(not(feature = "mock"))]
    {
        let url = format!("{}/kiro-gateway/access?_ts={}", API_BASE, Date::now() as u64);
        let response = api_get(&url)
            .abort_signal(Some(&signal))
            .header("Cache-Control", "no-cache, no-store, max-age=0")
            .header("Pragma", "no-cache")
            .send()
            .await
            .map_err(|e| format!("Network error: {:?}", e))?;
        if !response.ok() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!("Failed: {text}"));
        }
        response
            .json()
            .await
            .map_err(|e| format!("Parse error: {:?}", e))
    }
}
