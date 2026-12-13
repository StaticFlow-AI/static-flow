//! Display helpers for public gateway and usage pages.
use js_sys::Date;
use yew::prelude::*;

use crate::api::{LlmGatewayAccessResponse, LlmGatewayPublicKeyView};

/// One in-flight read per view. Replacing the read or leaving the page cancels
/// the browser fetch and prevents a late result from updating the next view.
#[derive(Default)]
pub(super) struct PendingFetch(Option<web_sys::AbortController>);

impl PendingFetch {
    pub fn cancel(&mut self) {
        if let Some(controller) = self.0.take() {
            controller.abort();
        }
    }

    pub fn start<T: 'static, F>(
        &mut self,
        request: impl FnOnce(web_sys::AbortSignal) -> F,
        finish: impl FnOnce(Result<T, String>) + 'static,
    ) where
        F: std::future::Future<Output = Result<T, String>> + 'static,
    {
        self.cancel();
        let Ok(controller) = web_sys::AbortController::new() else {
            finish(Err("浏览器未能初始化请求，请刷新页面".into()));
            return;
        };
        let signal = controller.signal();
        self.0 = Some(controller);
        let result = request(signal.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let response = result.await;
            if !signal.aborted() {
                finish(response);
            }
        });
    }
}

impl Drop for PendingFetch {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn masked_secret_value(value: &str) -> String {
    let len = value.chars().count().clamp(12, 32);
    "•".repeat(len)
}

#[derive(Properties, PartialEq)]
pub struct MaskedSecretCodeProps {
    pub value: String,
    pub copy_label: AttrValue,
    pub on_copy: Callback<(String, String)>,
    #[prop_or_default]
    pub code_class: Classes,
}

#[function_component(MaskedSecretCode)]
pub fn masked_secret_code(props: &MaskedSecretCodeProps) -> Html {
    let revealed = use_state(|| false);
    let value = props.value.clone();
    let visible_value = if *revealed { value.clone() } else { masked_secret_value(&value) };

    html! {
        <div class={classes!("flex", "items-start", "justify-between", "gap-3")}>
            <code class={classes!("min-w-0", "flex-1", "break-all", "font-mono", "text-xs", props.code_class.clone())}>
                { visible_value }
            </code>
            <div class={classes!("flex", "items-center", "gap-2", "shrink-0")}>
                <button
                    type="button"
                    class={classes!("btn-terminal", "!px-2.5", "!py-1.5", "!text-xs")}
                    title={if *revealed { "隐藏" } else { "显示" }}
                    aria-label={if *revealed { "隐藏" } else { "显示" }}
                    onclick={{
                        let revealed = revealed.clone();
                        Callback::from(move |_| revealed.set(!*revealed))
                    }}
                >
                    <i aria-hidden="true" class={classes!("fas", if *revealed { "fa-eye-slash" } else { "fa-eye" })}></i>
                </button>
                <button
                    type="button"
                    class={classes!("btn-terminal", "btn-terminal-primary", "!px-2.5", "!py-1.5", "!text-xs")}
                    title="复制"
                    aria-label="复制"
                    onclick={{
                        let on_copy = props.on_copy.clone();
                        let copy_label = props.copy_label.to_string();
                        let value = value.clone();
                        Callback::from(move |_| on_copy.emit((copy_label.clone(), value.clone())))
                    }}
                >
                    <i aria-hidden="true" class={classes!("fas", "fa-copy")}></i>
                </button>
            </div>
        </div>
    }
}

pub fn format_ms(ts_ms: i64) -> String {
    let d = Date::new(&wasm_bindgen::JsValue::from_f64(ts_ms as f64));
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        d.get_full_year(),
        d.get_month() + 1,
        d.get_date(),
        d.get_hours(),
        d.get_minutes(),
        d.get_seconds(),
    )
}

/// ISO-style UTC timestamp `"YYYY-MM-DD HH:MM:SS.sss"` (T replaced with space,
/// trailing Z trimmed). Used by the admin SSE stream pages where sub-second
/// precision is useful for debugging chunk ordering.
pub fn format_ms_iso(ts_ms: i64) -> String {
    Date::new(&wasm_bindgen::JsValue::from_f64(ts_ms as f64))
        .to_iso_string()
        .as_string()
        .unwrap_or_else(|| ts_ms.to_string())
        .replace('T', " ")
        .trim_end_matches('Z')
        .to_string()
}

pub fn usage_ratio(key: &LlmGatewayPublicKeyView) -> f64 {
    if key.quota_billable_limit == 0 {
        0.0
    } else {
        let used = (key.quota_billable_limit as i64 - key.remaining_billable).max(0) as f64;
        (used / key.quota_billable_limit as f64).clamp(0.0, 1.0)
    }
}

/// Format a number with comma separators: 1234567 → "1,234,567"
pub fn format_number_u64(n: u64) -> String {
    let s = n.to_string();
    let mut result = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(ch);
    }
    result
}

pub fn format_number_i64(n: i64) -> String {
    if n < 0 {
        format!("-{}", format_number_u64(n.unsigned_abs()))
    } else {
        format_number_u64(n as u64)
    }
}

pub fn token_usage_missing_label() -> &'static str {
    "token usage unavailable"
}

/// Tailwind class tuple `(border, bg, text, dark:text)` for a latency badge —
/// maps a latency value onto a green→red scale. Shared so the admin usage
/// tables and the public usage lookup render latency identically.
pub type LatencyBadgeColor = (&'static str, &'static str, &'static str, &'static str);

/// Render a latency in milliseconds as `"{n} ms"`, clamping negatives to 0.
pub fn format_latency_ms(latency_ms: i32) -> String {
    format!("{} ms", latency_ms.max(0))
}

/// Color scale for **first-token latency (首字延迟 / TTFT)**. This only covers
/// the window up to the first streamed byte, which stays small even when the
/// upstream is slow, so the thresholds are tight: `<3s` healthy · `<10s`
/// warning · `>=10s` slow.
pub fn first_token_latency_color(latency_ms: i32) -> LatencyBadgeColor {
    if latency_ms < 3_000 {
        ("border-emerald-500/20", "bg-emerald-500/10", "text-emerald-700", "dark:text-emerald-200")
    } else if latency_ms < 10_000 {
        ("border-amber-500/20", "bg-amber-500/10", "text-amber-700", "dark:text-amber-200")
    } else {
        ("border-red-500/20", "bg-red-500/10", "text-red-700", "dark:text-red-200")
    }
}

/// Color scale for **total request latency (整体延迟)**. This spans the whole
/// generation, so a streaming reasoning request can legitimately run well over
/// a minute. The range is therefore much wider than first-token latency and
/// uses five steps (keeping the original `1 : 3 : 6 : 12` spacing) so the
/// common band still shows gradient detail: `<8s` emerald · `<24s` lime ·
/// `<48s` amber · `<96s` orange · `>=96s` red.
pub fn total_latency_color(latency_ms: i32) -> LatencyBadgeColor {
    if latency_ms < 8_000 {
        ("border-emerald-500/20", "bg-emerald-500/10", "text-emerald-700", "dark:text-emerald-200")
    } else if latency_ms < 24_000 {
        ("border-lime-500/20", "bg-lime-500/10", "text-lime-700", "dark:text-lime-200")
    } else if latency_ms < 48_000 {
        ("border-amber-500/20", "bg-amber-500/10", "text-amber-700", "dark:text-amber-200")
    } else if latency_ms < 96_000 {
        ("border-orange-500/20", "bg-orange-500/10", "text-orange-700", "dark:text-orange-200")
    } else {
        ("border-red-500/20", "bg-red-500/10", "text-red-700", "dark:text-red-200")
    }
}

pub fn usage_error_summary(
    status_code: i32,
    error_message: Option<&str>,
    error_class: Option<&str>,
    session_blocked: bool,
) -> Option<String> {
    let message = error_message
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(message) = message {
        return Some(message.to_string());
    }

    let class = error_class.map(str::trim).filter(|value| !value.is_empty());
    if session_blocked {
        return Some(match class {
            Some(class) => format!("会话已永久封禁 · {class}"),
            None => "会话已永久封禁".to_string(),
        });
    }
    if let Some(class) = class {
        return Some(class.to_string());
    }
    (!(200..300).contains(&status_code)).then(|| format!("HTTP {status_code}"))
}

pub(super) fn resolved_public_url(path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    let origin = web_sys::window()
        .and_then(|window| window.location().origin().ok())
        .unwrap_or_default();
    if origin.is_empty() {
        path.to_string()
    } else {
        format!("{origin}{path}")
    }
}

pub fn resolved_base_url(access: &LlmGatewayAccessResponse) -> String {
    resolved_public_url(&access.base_url)
}

#[cfg(test)]
mod tests {
    use super::*;
#[test]
    fn usage_error_summary_prefers_error_message() {
        assert_eq!(
            usage_error_summary(
                423,
                Some("System messages are not allowed"),
                Some("upstream_user_error"),
                false
            )
            .as_deref(),
            Some("System messages are not allowed")
        );
    }

#[test]
    fn usage_error_summary_falls_back_to_class_and_status() {
        assert_eq!(
            usage_error_summary(423, Some("   "), Some("upstream_user_error"), false).as_deref(),
            Some("upstream_user_error")
        );
        assert_eq!(usage_error_summary(423, None, None, false).as_deref(), Some("HTTP 423"));
        assert_eq!(usage_error_summary(200, None, None, false), None);
    }

#[test]
    fn usage_error_summary_surfaces_session_blocked_without_message() {
        assert_eq!(
            usage_error_summary(403, None, Some("cyber_policy"), true).as_deref(),
            Some("会话已永久封禁 · cyber_policy")
        );
    }

#[test]
    fn format_latency_ms_clamps_negatives() {
        assert_eq!(format_latency_ms(1_234), "1234 ms");
        assert_eq!(format_latency_ms(0), "0 ms");
        assert_eq!(format_latency_ms(-5), "0 ms");
    }

#[test]
    fn first_token_latency_color_uses_tight_thresholds() {
        // healthy < 3s, warning < 10s, slow otherwise — boundaries are exclusive.
        assert_eq!(first_token_latency_color(2_999).0, "border-emerald-500/20");
        assert_eq!(first_token_latency_color(3_000).0, "border-amber-500/20");
        assert_eq!(first_token_latency_color(9_999).0, "border-amber-500/20");
        assert_eq!(first_token_latency_color(10_000).0, "border-red-500/20");
    }

#[test]
    fn total_latency_color_spans_a_wider_five_step_range() {
        assert_eq!(total_latency_color(7_999).0, "border-emerald-500/20");
        assert_eq!(total_latency_color(8_000).0, "border-lime-500/20");
        assert_eq!(total_latency_color(24_000).0, "border-amber-500/20");
        assert_eq!(total_latency_color(48_000).0, "border-orange-500/20");
        assert_eq!(total_latency_color(96_000).0, "border-red-500/20");
    }
}
