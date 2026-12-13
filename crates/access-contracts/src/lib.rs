//! Public HTTP payloads used by StaticFlow's Kiro and usage views.
//!
//! The access service owns persistence and administration. These mirrors are
//! portable across native and browser builds and contain no provider clients.

use serde::{Deserialize, Serialize};

/// Public key metadata exposed on the read-only LLM access page.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct LlmGatewayPublicKeyView {
    /// Stable identifier used to correlate a row with subsequent updates.
    pub id: String,
    /// Display name supplied by the gateway.
    pub name: String,
    /// Value of a key explicitly marked for public sharing.
    pub secret: String,
    /// Configured ceiling in billable tokens.
    pub quota_billable_limit: u64,
    /// Input tokens charged at the uncached rate.
    pub usage_input_uncached_tokens: u64,
    /// Input tokens served from cache.
    pub usage_input_cached_tokens: u64,
    /// Tokens produced by the model.
    pub usage_output_tokens: u64,
    /// Signed balance after usage charges.
    pub remaining_billable: i64,
    /// Most recent request timestamp, when available.
    pub last_used_at: Option<i64>,
}

/// Public payload returned by `/api/llm-gateway/access`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct LlmGatewayAccessResponse {
    /// Client endpoint base, absolute or relative to the site origin.
    pub base_url: String,
    /// Path prefix shared by gateway routes.
    pub gateway_path: String,
    /// API path to list models with the caller's key.
    pub model_catalog_path: String,
    /// Lifetime of the key lookup cache in seconds.
    pub auth_cache_ttl_seconds: u64,
    /// Keys explicitly shared for public use.
    pub keys: Vec<LlmGatewayPublicKeyView>,
    /// Snapshot creation time.
    pub generated_at: i64,
}

/// Cached public payload used for the first paint of `/llm-access`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct LlmGatewayPublicPageResponse {
    /// Connection information and public keys.
    pub access: LlmGatewayAccessResponse,
    /// Public support links and community information.
    pub support_config: LlmGatewaySupportConfigView,
    /// Published sponsorship acknowledgements.
    pub sponsors: PublicLlmGatewaySponsorsResponse,
    /// Snapshot creation time.
    pub generated_at: i64,
}

/// A key-scoped, paginated usage query.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct PublicLlmGatewayUsageLookupRequest {
    /// Caller-supplied key used to scope this query.
    pub api_key: String,
    /// Maximum number of events per page.
    pub limit: Option<usize>,
    /// Number of matching events skipped.
    pub offset: Option<usize>,
    /// Lower bound in Unix milliseconds.
    pub start_ms: Option<i64>,
    /// Upper bound in Unix milliseconds.
    pub end_ms: Option<i64>,
}

/// Aggregate consumption for the requested key.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct PublicLlmGatewayUsageKeyView {
    /// Display name supplied by the gateway.
    pub name: String,
    /// Provider assigned to this key.
    pub provider_type: String,
    /// Configured ceiling in billable tokens.
    pub quota_billable_limit: u64,
    /// Input tokens charged at the uncached rate.
    pub usage_input_uncached_tokens: u64,
    /// Input tokens served from cache.
    pub usage_input_cached_tokens: u64,
    /// Tokens produced by the model.
    pub usage_output_tokens: u64,
    /// Weighted tokens charged against the key.
    pub usage_billable_tokens: u64,
    /// Provider credits consumed.
    pub usage_credit_total: f64,
    /// Requests without a reported credit value.
    pub usage_credit_missing_events: u64,
    /// Signed balance after usage charges.
    pub remaining_billable: i64,
    /// Most recent request timestamp, when available.
    pub last_used_at: Option<i64>,
}

/// One user-visible request, including retry and streaming diagnostics.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct PublicLlmGatewayUsageEventView {
    /// Stable identifier used to correlate a row with subsequent updates.
    pub id: String,
    /// Name of the calling key.
    pub key_name: String,
    /// Selected upstream account, if dispatch started.
    pub account_name: Option<String>,
    /// HTTP method seen by the gateway.
    pub request_method: String,
    /// Request target recorded for this event.
    pub request_url: String,
    /// Total request duration in milliseconds.
    pub latency_ms: i32,
    /// Time spent awaiting a route in milliseconds.
    pub routing_wait_ms: Option<i32>,
    /// Time to receive upstream response headers in milliseconds.
    pub upstream_headers_ms: Option<i32>,
    /// Body transfer duration after headers in milliseconds.
    pub post_headers_body_ms: Option<i32>,
    /// Bytes read from the client.
    pub request_body_bytes: Option<u64>,
    /// Time spent reading the request body in milliseconds.
    pub request_body_read_ms: Option<i32>,
    /// Time spent parsing JSON in milliseconds.
    pub request_json_parse_ms: Option<i32>,
    /// Time before entering the handler in milliseconds.
    pub pre_handler_ms: Option<i32>,
    /// Time to first server-sent event in milliseconds.
    pub first_sse_write_ms: Option<i32>,
    /// Time to stream completion in milliseconds.
    pub stream_finish_ms: Option<i32>,
    /// Whether the stream reached its expected terminal event.
    pub stream_completed_cleanly: Option<bool>,
    /// Whether the client closed the connection.
    pub downstream_disconnect: Option<bool>,
    /// Last observed stream event type.
    pub final_event_type: Option<String>,
    /// Stream bytes delivered to the caller.
    pub bytes_streamed: Option<u64>,
    /// Unattributed latency in milliseconds.
    pub other_latency_ms: Option<i32>,
    /// Number of account switches caused by quota exhaustion.
    pub quota_failover_count: u64,
    /// Retries that reused an upstream account.
    #[serde(default)]
    pub same_account_retry_count: u64,
    /// Cumulative delay before same-account retries in milliseconds.
    #[serde(default)]
    pub same_account_retry_delay_ms: i64,
    /// Reasons recorded for same-account retries.
    #[serde(default)]
    pub same_account_retry_reasons: Vec<String>,
    /// Client-facing protocol path.
    pub endpoint: String,
    /// Model identifier from the request.
    pub model: Option<String>,
    /// HTTP outcome recorded by the gateway.
    pub status_code: i32,
    /// Input tokens charged at the uncached rate.
    pub input_uncached_tokens: u64,
    /// Input tokens served from cache.
    pub input_cached_tokens: u64,
    /// Tokens produced by the model.
    pub output_tokens: u64,
    /// Weighted tokens charged against the key.
    pub billable_tokens: u64,
    /// Whether token counts were unavailable.
    pub usage_missing: bool,
    /// Credits reported by the provider when known.
    pub credit_usage: Option<f64>,
    /// Whether provider credits were unavailable.
    pub credit_usage_missing: bool,
    /// Address recorded for the request.
    pub client_ip: String,
    /// Region associated with the client address.
    pub ip_region: String,
    /// Inline error message surfaced directly in the list (no detail view
    /// needed).
    #[serde(default)]
    pub error_message: Option<String>,
    /// Stable upstream error class for failed requests, when classified.
    #[serde(default)]
    pub error_class: Option<String>,
    /// Whether this event belongs to a permanently rejected Codex session.
    #[serde(default)]
    pub session_blocked: bool,
    /// Number of images returned by a Codex image generation/edit request.
    #[serde(default)]
    pub response_image_count: Option<i64>,
    /// Request timestamp.
    pub created_at: i64,
}

/// Time bucket used by the token trend chart.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct PublicLlmGatewayUsageChartPointView {
    /// Start of this time bucket in Unix milliseconds.
    pub bucket_start_ms: i64,
    /// Tokens consumed during the bucket.
    pub tokens: u64,
}

/// Usage page, totals and the trend for the same key.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct PublicLlmGatewayUsageLookupResponse {
    /// Summary for the queried key.
    pub key: PublicLlmGatewayUsageKeyView,
    /// Token use by interval.
    pub chart_points: Vec<PublicLlmGatewayUsageChartPointView>,
    /// Number of events matching the query.
    pub total: usize,
    /// Number of matching events skipped.
    pub offset: usize,
    /// Maximum number of events per page.
    pub limit: usize,
    /// Whether another page of events exists.
    pub has_more: bool,
    /// Usage before pagination.
    pub totals: UsageTotalsView,
    /// Ordered events in the requested page.
    pub events: Vec<PublicLlmGatewayUsageEventView>,
    /// Snapshot creation time.
    pub generated_at: i64,
}

/// Token and credit totals across all matches.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(default)]
pub struct UsageTotalsView {
    /// Number of included requests.
    pub event_count: usize,
    /// Input tokens charged at the uncached rate.
    pub input_uncached_tokens: u64,
    /// Input tokens served from cache.
    pub input_cached_tokens: u64,
    /// Tokens produced by the model.
    pub output_tokens: u64,
    /// Weighted tokens charged against the key.
    pub billable_tokens: u64,
    /// Sum of credit across all matches whose credit could be aggregated.
    /// Zero when talking to a server predating credit aggregation.
    pub credit_total: f64,
    /// Matches whose credit is not included in `credit_total`.
    pub credit_missing_events: u64,
}

/// Public acknowledgement returned after a token wish is queued.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct SubmitLlmGatewayTokenRequestResponse {
    /// Stable identifier assigned to the submission.
    pub request_id: String,
    /// State reported by the service.
    pub status: String,
}

/// Public support/community config rendered on `/llm-access`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct LlmGatewaySupportConfigView {
    /// Heading for the sponsorship section.
    pub sponsor_title: String,
    /// Description shown before submission.
    pub sponsor_intro: String,
    /// Community name.
    pub group_name: String,
    /// Public group identifier.
    pub qq_group_number: String,
    /// Invitation displayed alongside the group link.
    pub group_invite_text: String,
    /// Alipay payment image.
    pub alipay_qr_url: String,
    /// WeChat payment image.
    pub wechat_qr_url: String,
    /// Community invitation image.
    pub qq_group_qr_url: Option<String>,
    /// Snapshot creation time.
    pub generated_at: i64,
}

/// Public form payload for requesting to become a sponsor.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct SubmitLlmGatewaySponsorInput {
    /// Address for the submission receipt.
    pub requester_email: String,
    /// Message from the sponsor.
    pub sponsor_message: String,
    /// Name to show in acknowledgements.
    pub display_name: Option<String>,
    /// Optional GitHub profile name.
    pub github_id: Option<String>,
    /// Source page for the submission.
    pub frontend_page_url: Option<String>,
}

/// Public acknowledgement returned after a sponsor request is queued.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct SubmitLlmGatewaySponsorRequestResponse {
    /// Stable identifier assigned to the submission.
    pub request_id: String,
    /// State reported by the service.
    pub status: String,
    /// Whether the payment email was delivered to the mail service.
    pub payment_email_sent: bool,
}

/// Public thank-you card item for approved sponsors.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct PublicLlmGatewaySponsorView {
    /// Stable identifier assigned to the submission.
    pub request_id: String,
    /// Name to show in acknowledgements.
    pub display_name: Option<String>,
    /// Message from the sponsor.
    pub sponsor_message: String,
    /// Optional GitHub profile name.
    pub github_id: Option<String>,
    /// Time the request was processed.
    pub processed_at: Option<i64>,
}

/// Public response for approved sponsor cards.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct PublicLlmGatewaySponsorsResponse {
    /// Published sponsorship acknowledgements.
    pub sponsors: Vec<PublicLlmGatewaySponsorView>,
    /// Snapshot creation time.
    pub generated_at: i64,
}

/// Account availability and usage without credentials.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct KiroPublicStatusView {
    /// Display name supplied by the gateway.
    pub name: String,
    /// Account provider name.
    pub provider: Option<String>,
    /// Whether the account is excluded from routing.
    pub disabled: bool,
    /// Reason for excluding the account, if known.
    pub disabled_reason: Option<String>,
    /// Display name of the current plan.
    pub subscription_title: Option<String>,
    /// Used portion of the account allowance.
    pub current_usage: Option<f64>,
    /// Account allowance for the current period.
    pub usage_limit: Option<f64>,
    /// Unused allowance.
    pub remaining: Option<f64>,
    /// Time of the next allowance reset.
    pub next_reset_at: Option<i64>,
    /// Source and freshness of this snapshot.
    pub cache: KiroCacheView,
}

/// Public Kiro endpoint and account summaries.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct KiroAccessResponse {
    /// Client endpoint base, absolute or relative to the site origin.
    pub base_url: String,
    /// Path prefix shared by gateway routes.
    pub gateway_path: String,
    /// Lifetime of the key lookup cache in seconds.
    pub auth_cache_ttl_seconds: u64,
    /// Accounts included in the public view.
    pub accounts: Vec<KiroPublicStatusView>,
    /// Snapshot creation time.
    pub generated_at: i64,
}

/// Refresh status for the quota snapshot.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct KiroCacheView {
    /// State reported by the service.
    pub status: String,
    /// Configured polling interval in seconds.
    pub refresh_interval_seconds: u64,
    /// Most recent refresh attempt.
    pub last_checked_at: Option<i64>,
    /// Most recent successful refresh.
    pub last_success_at: Option<i64>,
    /// Public explanation of a failed refresh.
    pub error_message: Option<String>,
}
