use std::rc::Rc;

use gloo_events::EventListener;
use gloo_timers::callback::Timeout;
use wasm_bindgen::JsCast;
use web_sys::{HtmlInputElement, HtmlTextAreaElement, KeyboardEvent};
use yew::prelude::*;
use yew_router::prelude::Link;

use crate::{
    api::{
        fetch_llm_gateway_access, fetch_llm_gateway_public_page,
        submit_llm_gateway_sponsor_request, submit_llm_gateway_token_request,
        LlmGatewayAccessResponse, LlmGatewayPublicKeyView, LlmGatewaySupportConfigView,
        PublicLlmGatewaySponsorView, SubmitLlmGatewaySponsorInput, API_BASE,
    },
    components::copy_button::copy_to_clipboard,
    pages::llm_access_shared::{
        format_ms, format_number_i64, format_number_u64, resolved_base_url, usage_ratio,
        MaskedSecretCode, PendingFetch,
    },
    router::Route,
};

fn github_avatar_url(github_id: &str) -> String {
    format!("https://github.com/{}.png?size=96", github_id.trim())
}

fn github_profile_url(github_id: &str) -> String {
    format!("https://github.com/{}", github_id.trim())
}

fn resolve_support_asset_url(path_or_url: &str) -> String {
    let normalized = path_or_url.trim();
    if normalized.starts_with("http://")
        || normalized.starts_with("https://")
        || normalized.starts_with("data:")
    {
        normalized.to_string()
    } else if normalized.starts_with("/api/") {
        format!("{}{}", API_BASE.trim_end_matches("/api"), normalized)
    } else {
        normalized.to_string()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ActiveModal {
    None,
    TokenWish,
    Sponsor,
}

enum ModalAction {
    Open(ActiveModal),
    Close(ActiveModal),
}

impl Reducible for ActiveModal {
    type Action = ModalAction;

    fn reduce(self: Rc<Self>, action: Self::Action) -> Rc<Self> {
        match action {
            ModalAction::Open(next) => Rc::new(next),
            ModalAction::Close(target) if target == *self => Rc::new(Self::None),
            // The user may have switched forms before a previous submission
            // completed.
            ModalAction::Close(_) => self,
        }
    }
}

#[derive(Properties, PartialEq)]
struct PublicKeyCardProps {
    key_item: LlmGatewayPublicKeyView,
    on_copy: Callback<(String, String)>,
    on_refresh: Callback<(String, String)>,
    refreshing: bool,
}

#[function_component(PublicKeyCard)]
fn public_key_card(props: &PublicKeyCardProps) -> Html {
    let key_item = props.key_item.clone();
    let usage_percent = (usage_ratio(&key_item) * 100.0).round() as i32;
    html! {
        <article class="sf-card overflow-hidden rounded-[12px] border border-[var(--border)] bg-[var(--surface)] p-5 transition-colors hover:border-[var(--border-strong,var(--primary))]">
            <div class="flex items-center justify-between gap-3">
                <h3 class="m-0 font-serif text-lg font-normal text-[var(--text)]">
                    { key_item.name.clone() }
                </h3>
                <button
                    type="button"
                    class="sf-btn sf-btn--secondary inline-flex h-7 w-7 items-center justify-center rounded-[6px] border border-[var(--border)] bg-transparent text-xs text-[var(--muted)] transition-colors hover:border-[var(--primary)] hover:text-[var(--primary)] disabled:cursor-not-allowed disabled:opacity-50"
                    title="刷新额度"
                    aria-label="刷新额度"
                    onclick={{
                        let on_refresh = props.on_refresh.clone();
                        let key_id = key_item.id.clone();
                        let key_name = key_item.name.clone();
                        Callback::from(move |_| on_refresh.emit((key_id.clone(), key_name.clone())))
                    }}
                    disabled={props.refreshing}
                >
                    <i aria-hidden="true" class={classes!("fas", if props.refreshing { "fa-spinner animate-spin" } else { "fa-rotate-right" })} />
                </button>
            </div>
            <div class="mt-3 rounded-[8px] border border-[var(--border)] bg-[var(--surface-sunk,var(--surface-alt))] px-3 py-2.5 text-[var(--text)]">
                <MaskedSecretCode
                    value={key_item.secret.clone()}
                    copy_label={"Key"}
                    on_copy={props.on_copy.clone()}
                    code_class={classes!("text-[var(--text)]")}
                />
            </div>
            <div class="mt-4 grid grid-cols-2 gap-3">
                <div>
                    <div class="font-mono text-[11px] uppercase tracking-[0.12em] text-[var(--muted)]">{ "剩余" }</div>
                    <div class="mt-1 font-mono text-2xl font-medium tabular-nums text-[var(--text)]">
                        { format_number_i64(key_item.remaining_billable) }
                    </div>
                </div>
                <div>
                    <div class="font-mono text-[11px] uppercase tracking-[0.12em] text-[var(--muted)]">{ "总额度" }</div>
                    <div class="mt-1 font-mono text-2xl font-medium tabular-nums text-[var(--text)]">
                        { format_number_u64(key_item.quota_billable_limit) }
                    </div>
                </div>
            </div>
            <div class="mt-4">
                <div class="flex items-center justify-between font-mono text-[11px] uppercase tracking-[0.12em] text-[var(--muted)]">
                    <span>{ "用量" }</span>
                    <span class="tabular-nums">{ format!("{usage_percent}%") }</span>
                </div>
                <div class="mt-1.5 h-1.5 overflow-hidden rounded-full bg-[var(--surface-alt)]">
                    <div
                        class="h-full rounded-full bg-[var(--primary)] transition-[width] duration-300"
                        style={format!("width: {}%;", usage_percent.clamp(0, 100))}
                    />
                </div>
                <div class="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 font-mono text-[11px] tabular-nums text-[var(--muted)]">
                    <span>{ format!("in {}", format_number_u64(key_item.usage_input_uncached_tokens)) }</span>
                    <span>{ format!("cache {}", format_number_u64(key_item.usage_input_cached_tokens)) }</span>
                    <span>{ format!("out {}", format_number_u64(key_item.usage_output_tokens)) }</span>
                    if let Some(ts) = key_item.last_used_at {
                        <span class="ml-auto">{ format_ms(ts) }</span>
                    }
                </div>
            </div>
        </article>
    }
}

#[function_component(LlmAccessPage)]
pub fn llm_access_page() -> Html {
    let access = use_state(|| None::<LlmGatewayAccessResponse>);
    let loading = use_state(|| true);
    let error = use_state(|| None::<String>);
    let support_config = use_state(|| None::<LlmGatewaySupportConfigView>);
    let toast = use_state(|| None::<(String, bool)>);
    let toast_timeout = use_mut_ref(|| None::<Timeout>);
    let refreshing_key = use_state(|| None::<String>);
    let active_modal = use_reducer_eq(|| ActiveModal::None);
    let qr_zoomed = use_state(|| false);
    // Token wish form
    let wish_quota = use_state(String::new);
    let wish_reason = use_state(String::new);
    let wish_email = use_state(String::new);
    let wish_submitting = use_state(|| false);
    let wish_feedback = use_state(|| None::<(String, bool)>);
    // Sponsors
    let sponsors = use_state(Vec::<PublicLlmGatewaySponsorView>::new);
    let sponsor_email = use_state(String::new);
    let sponsor_display_name = use_state(String::new);
    let sponsor_github_id = use_state(String::new);
    let sponsor_message = use_state(String::new);
    let sponsor_submitting = use_state(|| false);
    let sponsor_feedback = use_state(|| None::<(String, bool)>);

    let pending = use_mut_ref(PendingFetch::default);
    let load_page = {
        let pending = pending.clone();
        let access = access.clone();
        let loading = loading.clone();
        let error = error.clone();
        let support_config = support_config.clone();
        let sponsors = sponsors.clone();
        Callback::from(move |()| {
            loading.set(true);
            error.set(None);
            let access = access.clone();
            let loading = loading.clone();
            let error = error.clone();
            let support_config = support_config.clone();
            let sponsors = sponsors.clone();
            pending
                .borrow_mut()
                .start(fetch_llm_gateway_public_page, move |result| {
                    match result {
                    Ok(data) => {
                        access.set(Some(data.access));
                        support_config.set(Some(data.support_config));
                        sponsors.set(data.sponsors.sponsors);
                    },
                    Err(_) => error.set(Some("暂时无法加载公开密钥。".to_owned())),
                }
                loading.set(false);
                });
        })
    };
    {
        let load_page = load_page.clone();
        use_effect_with((), move |_| load_page.emit(()));
    }
    let close_modal = {
        let active_modal = active_modal.clone();
        Callback::from(move |_: MouseEvent| {
            active_modal.dispatch(ModalAction::Close(*active_modal))
        })
    };
    {
        let qr_zoomed = qr_zoomed.clone();
        let active_modal = active_modal.clone();
        use_effect_with((*qr_zoomed, *active_modal), move |&(zoomed, current)| {
            let listener = web_sys::window()
                .filter(|_| zoomed || current != ActiveModal::None)
                .map(|window| {
                    EventListener::new(&window, "keydown", move |event| {
                        let key = event.dyn_ref::<KeyboardEvent>().map(KeyboardEvent::key);
                        match key.as_deref() {
                            Some("Escape") if zoomed => qr_zoomed.set(false),
                            Some("Escape") => active_modal.dispatch(ModalAction::Close(current)),
                            _ => {},
                        }
                    })
                });
            move || drop(listener)
        });
    }

    let show_toast = {
        let toast = toast.clone();
        let toast_timeout = toast_timeout.clone();
        move |msg: String, is_error: bool, duration_ms: u32| {
            toast.set(Some((msg, is_error)));
            toast_timeout.borrow_mut().take();
            let toast = toast.clone();
            let clear_handle = toast_timeout.clone();
            let timeout = Timeout::new(duration_ms, move || {
                toast.set(None);
                clear_handle.borrow_mut().take();
            });
            *toast_timeout.borrow_mut() = Some(timeout);
        }
    };

    let on_copy = {
        let show_toast = show_toast.clone();
        Callback::from(move |(label, value): (String, String)| {
            let show_toast = show_toast.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if copy_to_clipboard(&value).await {
                    show_toast(format!("已复制{label}"), false, 1800);
                } else {
                    show_toast("复制失败，请手动选择文本".into(), true, 3500);
                }
            });
        })
    };

    let on_refresh_key = {
        let access = access.clone();
        let refreshing_key = refreshing_key.clone();
        let show_toast = show_toast.clone();
        Callback::from(move |(key_id, key_name): (String, String)| {
            refreshing_key.set(Some(key_id));
            let access = access.clone();
            let refreshing_key = refreshing_key.clone();
            let show_toast = show_toast.clone();
            pending.borrow_mut().start(fetch_llm_gateway_access, move |result| {
                match result {
                    Ok(data) => {
                        access.set(Some(data));
                        show_toast(format!("已刷新 {}", key_name), false, 2200);
                    },
                    Err(_) => show_toast("刷新失败，请稍后重试".into(), true, 2200),
                }
                refreshing_key.set(None);
            });
        })
    };

    let on_submit_token_wish = {
        let wish_quota = wish_quota.clone();
        let wish_reason = wish_reason.clone();
        let wish_email = wish_email.clone();
        let wish_submitting = wish_submitting.clone();
        let wish_feedback = wish_feedback.clone();
        let active_modal = active_modal.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let quota_raw = (*wish_quota).trim().to_string();
            let reason = (*wish_reason).trim().to_string();
            let email = (*wish_email).trim().to_string();
            let Ok(quota) = quota_raw.parse::<u64>() else {
                wish_feedback.set(Some(("token 量必须是正整数".to_string(), true)));
                return;
            };
            if quota == 0 || reason.is_empty() || email.is_empty() {
                wish_feedback.set(Some(("token 量、缘由和邮箱都必须填写".to_string(), true)));
                return;
            }
            let frontend_page_url = web_sys::window().and_then(|w| w.location().href().ok());
            let wish_quota = wish_quota.clone();
            let wish_reason = wish_reason.clone();
            let wish_email = wish_email.clone();
            let wish_submitting = wish_submitting.clone();
            let wish_feedback = wish_feedback.clone();
            let active_modal = active_modal.clone();
            wish_submitting.set(true);
            wish_feedback.set(None);
            wasm_bindgen_futures::spawn_local(async move {
                match submit_llm_gateway_token_request(
                    quota,
                    &reason,
                    &email,
                    frontend_page_url.as_deref(),
                )
                .await
                {
                    Ok(_) => {
                        wish_quota.set(String::new());
                        wish_reason.set(String::new());
                        wish_email.set(String::new());
                        wish_feedback.set(Some((
                            "许愿已提交，审核通过后会创建 token 并发送到你的邮箱。".to_string(),
                            false,
                        )));
                        active_modal.dispatch(ModalAction::Close(ActiveModal::TokenWish));
                    },
                    Err(err) => {
                        wish_feedback.set(Some((err, true)));
                    },
                }
                wish_submitting.set(false);
            });
        })
    };

    let on_submit_sponsor = {
        let sponsor_email = sponsor_email.clone();
        let sponsor_display_name = sponsor_display_name.clone();
        let sponsor_github_id = sponsor_github_id.clone();
        let sponsor_message = sponsor_message.clone();
        let sponsor_submitting = sponsor_submitting.clone();
        let sponsor_feedback = sponsor_feedback.clone();
        let active_modal = active_modal.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let email = (*sponsor_email).trim().to_string();
            let display_name = (*sponsor_display_name).trim().to_string();
            let github_id = (*sponsor_github_id).trim().to_string();
            let message = (*sponsor_message).trim().to_string();
            if email.is_empty() || message.is_empty() {
                sponsor_feedback.set(Some(("邮箱和留言都必须填写".to_string(), true)));
                return;
            }
            let frontend_page_url = web_sys::window().and_then(|w| w.location().href().ok());
            let sponsor_email = sponsor_email.clone();
            let sponsor_display_name = sponsor_display_name.clone();
            let sponsor_github_id = sponsor_github_id.clone();
            let sponsor_message = sponsor_message.clone();
            let sponsor_submitting = sponsor_submitting.clone();
            let sponsor_feedback = sponsor_feedback.clone();
            let active_modal = active_modal.clone();
            sponsor_submitting.set(true);
            sponsor_feedback.set(None);
            wasm_bindgen_futures::spawn_local(async move {
                let input = SubmitLlmGatewaySponsorInput {
                    requester_email: email,
                    sponsor_message: message,
                    display_name: (!display_name.is_empty()).then_some(display_name),
                    github_id: (!github_id.is_empty()).then_some(github_id),
                    frontend_page_url,
                };
                match submit_llm_gateway_sponsor_request(&input).await {
                    Ok(response) => {
                        sponsor_email.set(String::new());
                        sponsor_display_name.set(String::new());
                        sponsor_github_id.set(String::new());
                        sponsor_message.set(String::new());
                        let feedback = if response.payment_email_sent {
                            "收款码和付款说明已发到你的邮箱，付款后请直接回复那封邮件。".to_string()
                        } else {
                            format!(
                                "赞助请求已记录（状态 \
                                 {}），付款说明邮件暂未发出，可通过群或邮箱联系。",
                                response.status
                            )
                        };
                        sponsor_feedback.set(Some((feedback, false)));
                        active_modal.dispatch(ModalAction::Close(ActiveModal::Sponsor));
                    },
                    Err(err) => sponsor_feedback.set(Some((err, true))),
                }
                sponsor_submitting.set(false);
            });
        })
    };

    // Pre-compute QR URL for lightbox (accessible outside content closure)
    let group_qr_url_for_lightbox = (*support_config)
        .as_ref()
        .and_then(|c| c.qq_group_qr_url.as_deref())
        .map(resolve_support_asset_url);

    let secondary_btn_class = "sf-btn sf-btn--secondary inline-flex items-center gap-1.5 \
                               rounded-[8px] border border-[var(--border-strong,var(--border))] \
                               bg-transparent px-3 py-1.5 font-mono text-xs text-[var(--text)] \
                               no-underline transition-colors hover:bg-[var(--surface-alt)]";
    let primary_btn_class = "sf-btn sf-btn--primary inline-flex items-center gap-1.5 \
                             rounded-[8px] bg-[var(--primary)] px-3.5 py-1.5 font-mono text-xs \
                             font-medium text-[var(--on-primary,#FAF9F5)] no-underline \
                             transition-colors hover:bg-[var(--primary-hover,#B85735)] \
                             disabled:cursor-not-allowed disabled:opacity-50";

    let render_feedback_banner = |message: String, is_error: bool| -> Html {
        html! {
            <div class={classes!(
                "mt-4",
                "rounded-[10px]",
                "border",
                "px-4",
                "py-3",
                "font-mono",
                "text-xs",
                "leading-relaxed",
                if is_error {
                    "border-[var(--err,#B8443A)]/35 bg-[var(--err-soft,rgba(184,68,58,0.10))] text-[var(--err,#B8443A)]"
                } else {
                    "border-[var(--ok,#4E7A51)]/35 bg-[var(--ok-soft,rgba(78,122,81,0.10))] text-[var(--ok,#4E7A51)]"
                }
            )}>
                { message }
            </div>
        }
    };

    let content = if *loading {
        html! {
            <div class="mt-10 rounded-[12px] border border-[var(--border)] bg-[var(--surface)] px-5 py-12 text-center font-mono text-sm text-[var(--muted)]">
                { "正在加载公开 Key 列表..." }
            </div>
        }
    } else if let Some(err) = (*error).clone() {
        html! {
            <div class="mt-10 rounded-[12px] border border-[var(--err,#B8443A)]/35 bg-[var(--err-soft,rgba(184,68,58,0.10))] px-5 py-5 font-mono text-sm text-[var(--err,#B8443A)]">
                <span role="alert">{ err }</span>
                <button type="button" class={secondary_btn_class} onclick={load_page.reform(|_: MouseEvent| ())}>{"重试"}</button>
            </div>
        }
    } else if let Some(access) = (*access).as_ref() {
        let base_url = resolved_base_url(access);
        let support_config_value = (*support_config).clone();
        let group_name = support_config_value
            .as_ref()
            .map(|c| c.group_name.clone())
            .unwrap_or_else(|| "美区词元魔盗团".to_string());
        let group_number = support_config_value
            .as_ref()
            .map(|c| c.qq_group_number.clone())
            .unwrap_or_default();
        let group_qr_url = support_config_value
            .as_ref()
            .and_then(|c| c.qq_group_qr_url.as_deref())
            .map(resolve_support_asset_url);

        html! {
            <>
                // Editorial Page Header
                <section class="sf-card rounded-[12px] border border-[var(--border)] bg-[var(--surface)] p-6 sm:p-7">
                    <div class="flex flex-wrap items-start justify-between gap-4">
                        <div>
                            <div class="mb-2 flex flex-wrap items-center gap-2.5">
                                <span class="sf-chip sf-chip--active inline-flex items-center rounded-full border border-[var(--primary)]/35 bg-[var(--primary-soft,rgba(201,100,66,0.12))] px-2.5 py-0.5 font-mono text-[11px] uppercase tracking-[0.14em] text-[var(--primary)]">
                                    { "KIRO  /  API ACCESS" }
                                </span>
                                <span class="rounded-full border border-[var(--border)] bg-[var(--surface-alt)] px-2.5 py-0.5 font-mono text-[11px] tabular-nums text-[var(--muted)]">
                                    { format!("{} 把公开密钥", access.keys.len()) }
                                </span>
                            </div>
                            <h1 class="m-0 font-serif text-[clamp(1.75rem,3vw,2.375rem)] font-normal leading-[1.15] tracking-[-0.02em] text-[var(--text)]">
                                { "Kiro 接入与用量" }
                            </h1>
                        </div>

                        <div class="flex flex-wrap items-center gap-2">
                            <button
                                type="button"
                                class={primary_btn_class}
                                onclick={{
                                    let on_copy = on_copy.clone();
                                    let base_url = base_url.clone();
                                    Callback::from(move |_| on_copy.emit(("Base URL".to_string(), base_url.clone())))
                                }}
                            >
                                <i aria-hidden="true" class="fas fa-copy" />
                                <span>{ "复制 Base URL" }</span>
                            </button>
                            <Link<Route> to={Route::LlmAccessUsage} classes={secondary_btn_class}>
                                <i aria-hidden="true" class="fas fa-chart-line" />
                                <span>{ "查询用量" }</span>
                            </Link<Route>>
                        </div>
                    </div>

                    <div class="mt-4 rounded-[8px] border border-[var(--border)] bg-[var(--surface-sunk,var(--surface-alt))] px-3.5 py-2.5">
                        <div class="font-mono text-[10px] uppercase tracking-[0.12em] text-[var(--muted)]">
                            { "ENDPOINT BASE URL" }
                        </div>
                        <code class="mt-1 block break-all font-mono text-sm text-[var(--text)]">
                            { base_url.clone() }
                        </code>
                    </div>
                </section>

                <div class="mt-4 grid gap-3 sm:grid-cols-2">
                    {for [
                        (Route::LlmAccessGuide, "fa-code", "接入帮助", "Responses、Messages 与流式请求"),
                        (Route::KiroAccess, "fa-terminal", "客户端配置", "连接 OpenAI SDK 或 Claude Code"),
                    ].into_iter().map(|(route, icon, title, description)| html! {
                        <Link<Route> to={route}
                            classes="sf-card flex items-center justify-between gap-3 rounded-[12px] border border-[var(--border)] bg-[var(--surface)] p-4 no-underline hover:border-[var(--primary)]">
                            <div class="flex items-center gap-3.5">
                                <span class="inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-[8px] bg-[var(--surface-alt)] text-[var(--primary)]"><i aria-hidden="true" class={classes!("fas", icon)} /></span>
                                <div>
                                    <h2 class="m-0 font-serif text-lg font-normal text-[var(--text)]">{title}</h2>
                                    <p class="m-0 mt-0.5 text-xs text-[var(--muted)]">{description}</p>
                                </div>
                            </div>
                            <span aria-hidden="true" class="text-[var(--muted)]">{"→"}</span>
                        </Link<Route>>
                    })}
                </div>

                // Public Keys Section
                <section class="mt-8">
                    <div class="mb-3 flex items-baseline justify-between">
                        <h2 class="m-0 font-serif text-xl font-normal text-[var(--text)]">
                            { "公开 Key" }
                        </h2>
                        <span class="font-mono text-[11px] uppercase tracking-[0.12em] text-[var(--muted)]">
                            { "PUBLIC KEYS" }
                        </span>
                    </div>
                    if access.keys.is_empty() {
                        <div class="rounded-[12px] border border-[var(--border)] bg-[var(--surface)] px-5 py-10 text-center font-mono text-sm text-[var(--muted)]">
                            { "当前没有公开放出的 Key" }
                        </div>
                    } else {
                        <div class="grid gap-4 lg:grid-cols-2">
                            { for access.keys.iter().map(|key_item| html! {
                                <PublicKeyCard
                                    key={key_item.id.clone()}
                                    key_item={key_item.clone()}
                                    on_copy={on_copy.clone()}
                                    on_refresh={on_refresh_key.clone()}
                                    refreshing={(*refreshing_key).as_deref() == Some(key_item.id.as_str())}
                                />
                            }) }
                        </div>
                    }
                </section>

                // Community Action Buttons
                <section class="mt-6 flex flex-wrap items-center gap-2.5">
                    <button
                        type="button"
                        class={primary_btn_class}
                        disabled={*wish_submitting}
                        onclick={{
                            let active_modal = active_modal.clone();
                            Callback::from(move |_| active_modal.dispatch(ModalAction::Open(ActiveModal::TokenWish)))
                        }}
                    >
                        <i aria-hidden="true" class="fas fa-wand-magic-sparkles" />
                        <span>{ "许愿 Token" }</span>
                    </button>
                    <button
                        type="button"
                        class={secondary_btn_class}
                        disabled={*sponsor_submitting}
                        onclick={{
                            let active_modal = active_modal.clone();
                            Callback::from(move |_| active_modal.dispatch(ModalAction::Open(ActiveModal::Sponsor)))
                        }}
                    >
                        <i aria-hidden="true" class="fas fa-mug-hot" />
                        <span>{ "赞助站点" }</span>
                    </button>
                    <a href="https://github.com/StaticFlow-AI/static-flow" target="_blank" rel="noopener noreferrer" class={secondary_btn_class}>
                        <i aria-hidden="true" class="fab fa-github" />{"站点源码"}
                    </a>
                </section>

                // QQ Group Card
                if !group_number.is_empty() {
                    <section class="sf-card mt-6 rounded-[12px] border border-[var(--border)] bg-[var(--surface)] p-5">
                        <div class="flex flex-wrap items-start gap-4">
                            if let Some(group_qr_url) = group_qr_url.clone() {
                                <div
                                    class="shrink-0 cursor-pointer overflow-hidden rounded-[8px] border border-[var(--border)] bg-white transition-colors hover:border-[var(--primary)]"
                                    onclick={{
                                        let qr_zoomed = qr_zoomed.clone();
                                        Callback::from(move |_: MouseEvent| qr_zoomed.set(true))
                                    }}
                                    role="button"
                                    tabindex="0"
                                    aria-label="放大查看 QR 码"
                                >
                                    <img
                                        src={group_qr_url}
                                        alt="QQ group QR"
                                        class="block h-20 w-20 object-cover"
                                        loading="lazy"
                                    />
                                </div>
                            }
                            <div class="min-w-0 flex-1">
                                <div class="flex flex-wrap items-center gap-2.5">
                                    <h2 class="m-0 font-serif text-lg font-normal text-[var(--text)]">
                                        { group_name.clone() }
                                    </h2>
                                    <span class="font-mono text-xs tabular-nums text-[var(--muted)]">
                                        { group_number.clone() }
                                    </span>
                                    <button
                                        type="button"
                                        class="rounded-[6px] border border-[var(--border)] px-2 py-0.5 font-mono text-[11px] text-[var(--muted)] transition-colors hover:border-[var(--primary)] hover:text-[var(--primary)]"
                                        onclick={{
                                            let on_copy = on_copy.clone();
                                            let group_number = group_number.clone();
                                            Callback::from(move |_| on_copy.emit(("群号".to_string(), group_number.clone())))
                                        }}
                                    >
                                        <i aria-hidden="true" class="fas fa-copy mr-1" />
                                        { "复制" }
                                    </button>
                                </div>
                                <p class="m-0 mt-2 text-sm leading-relaxed text-[var(--muted)]">
                                    { "欢迎加 QQ 群一起交流模型、分享 prompt，遇到接入问题也能快速解决。扫码或搜群号直接加入 🎉" }
                                </p>
                            </div>
                        </div>
                    </section>
                }

                // Inline feedback banners after modal submission
                if let Some((message, is_error)) = (*wish_feedback).clone() {
                    { render_feedback_banner(message, is_error) }
                }
                if let Some((message, is_error)) = (*sponsor_feedback).clone() {
                    { render_feedback_banner(message, is_error) }
                }

                // Sponsor Thank-You Wall
                if !sponsors.is_empty() {
                    <section class="mt-8">
                        <div class="mb-3 flex items-baseline justify-between">
                            <h2 class="m-0 font-serif text-xl font-normal text-[var(--text)]">
                                { "Sponsor 感谢墙" }
                            </h2>
                            <span class="font-mono text-[11px] uppercase tracking-[0.12em] text-[var(--muted)]">
                                { "SPONSORS" }
                            </span>
                        </div>
                            <div class="grid gap-3 lg:grid-cols-2">
                                { for sponsors.iter().map(|item| {
                                    let github_id = item.github_id.clone();
                                    let avatar_url = github_id.as_deref().map(github_avatar_url).unwrap_or_default();
                                    let profile_url = github_id.as_deref().map(github_profile_url).unwrap_or_default();
                                    let display_name = item
                                        .display_name
                                        .clone()
                                        .filter(|v| !v.trim().is_empty())
                                        .unwrap_or_else(|| {
                                            github_id
                                                .as_ref()
                                                .map(|id| format!("@{id}"))
                                                .unwrap_or_else(|| "匿名".to_string())
                                        });
                                    html! {
                                        <article class="sf-card rounded-[12px] border border-[var(--border)] bg-[var(--surface)] p-4 transition-colors hover:border-[var(--border-strong,var(--primary))]">
                                            <div class="flex items-start gap-3">
                                                if let Some(gid) = github_id {
                                                    <a href={profile_url} target="_blank" rel="noreferrer noopener" class="shrink-0">
                                                        <img
                                                            src={avatar_url}
                                                            alt={gid}
                                                            class="h-10 w-10 rounded-full border border-[var(--border)] object-cover"
                                                            loading="lazy"
                                                        />
                                                    </a>
                                                } else {
                                                    <div class="flex h-10 w-10 shrink-0 items-center justify-center rounded-full border border-[var(--warn,#A66B2B)]/30 bg-[var(--warn-soft,rgba(166,107,43,0.10))] text-[var(--warn,#A66B2B)]">
                                                        <i aria-hidden="true" class="fas fa-mug-hot text-sm" />
                                                    </div>
                                                }
                                                <div class="min-w-0 flex-1">
                                                    <div class="flex flex-wrap items-center gap-2">
                                                        <span class="font-serif text-base font-normal text-[var(--text)]">
                                                            { display_name }
                                                        </span>
                                                        if let Some(ts) = item.processed_at {
                                                            <span class="font-mono text-[11px] tabular-nums text-[var(--muted)]">
                                                                { format_ms(ts) }
                                                            </span>
                                                        }
                                                    </div>
                                                    <p class="m-0 mt-2 whitespace-pre-wrap break-words text-sm leading-relaxed text-[var(--text-2,var(--text))]">
                                                        { item.sponsor_message.clone() }
                                                    </p>
                                                </div>
                                            </div>
                                        </article>
                                    }
                                }) }
                            </div>
                    </section>
                }
            </>
        }
    } else {
        Html::default()
    };

    let ic = "sf-input mt-1 w-full rounded-[8px] border border-[var(--border)] bg-[var(--bg)] \
              px-3 py-2 font-mono text-sm text-[var(--text)] placeholder-[var(--muted)] \
              transition-colors focus:border-[var(--primary)] focus:outline-none";
    let ic_mono_xs = "sf-textarea mt-1 w-full resize-y rounded-[8px] border \
                      border-[var(--border)] bg-[var(--bg)] px-3 py-2 font-mono text-xs \
                      text-[var(--text)] placeholder-[var(--muted)] transition-colors \
                      focus:border-[var(--primary)] focus:outline-none";
    let modal_overlay_class = "fixed inset-0 z-[100] flex items-center justify-center \
                               bg-[rgba(20,20,19,0.52)] p-4 backdrop-blur-[2px] \
                               dark:bg-[rgba(0,0,0,0.72)]";
    let modal_card_class = "w-full max-w-lg rounded-[12px] border \
                            border-[var(--border-strong,var(--border))] bg-[var(--surface)] p-6 \
                            shadow-[var(--shadow-lg)]";
    let modal_error_class = "rounded-[8px] border border-[var(--err,#B8443A)]/35 \
                             bg-[var(--err-soft,rgba(184,68,58,0.10))] px-3 py-2 font-mono \
                             text-xs text-[var(--err,#B8443A)]";

    html! {
        <main class="relative min-h-screen bg-[var(--bg)]">
            <div class="relative mx-auto max-w-[960px] px-4 pb-20 pt-10 sm:px-6 md:pt-14">
                { content }
            </div>

            // Warm QR Lightbox Overlay
            if *qr_zoomed {
                if let Some(ref lightbox_url) = group_qr_url_for_lightbox {
                    <div
                        class="fixed inset-0 z-[100] flex cursor-pointer items-center justify-center bg-[rgba(250,249,245,0.96)] p-4 backdrop-blur-[2px] dark:bg-[rgba(20,20,19,0.96)]"
                        role="dialog"
                        aria-label="群二维码"
                        aria-modal="true"
                        onclick={{ let qr_zoomed = qr_zoomed.clone(); Callback::from(move |_: MouseEvent| qr_zoomed.set(false)) }}
                    >
                        <img
                            src={lightbox_url.clone()}
                            alt="QQ group QR code"
                            class="max-h-[80vh] max-w-[90vw] rounded-[12px] border border-[var(--border)] bg-white shadow-[var(--shadow-lg)]"
                            onclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
                        />
                    </div>
                }
            }

            // Modal: Token Wish
            if *active_modal == ActiveModal::TokenWish {
                <div
                    class={modal_overlay_class}
                    role="dialog"
                    aria-label="许愿 Token"
                    aria-modal="true"
                    onclick={close_modal.clone()}
                >
                    <div
                        class={modal_card_class}
                        onclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
                    >
                        <div class="flex items-center justify-between gap-3">
                            <h2 class="m-0 font-serif text-xl font-normal text-[var(--text)]">{ "许愿 Token" }</h2>
                            <button
                                type="button"
                                aria-label="关闭"
                                class={secondary_btn_class}
                                onclick={close_modal.clone()}
                            >
                                <i aria-hidden="true" class="fas fa-xmark" />
                            </button>
                        </div>
                        <p class="m-0 mt-2 font-mono text-xs text-[var(--muted)]">
                            { "提交额度申请，审核通过后 token 会发到你的邮箱。" }
                        </p>
                        <form onsubmit={on_submit_token_wish}>
                            <fieldset class="mt-4 grid min-w-0 gap-3" disabled={*wish_submitting}>
                                <div class="grid gap-3 sm:grid-cols-2">
                                    <label class="text-sm">
                                        <span class="font-mono text-xs text-[var(--muted)]">{ "token 量" }</span>
                                        <input
                                            type="number"
                                            min="1"
                                            step="1"
                                            placeholder="500000"
                                            class={ic}
                                            value={(*wish_quota).clone()}
                                            required=true
                                            oninput={{ let s = wish_quota.clone(); Callback::from(move |e: InputEvent| { if let Some(t) = e.target_dyn_into::<HtmlInputElement>() { s.set(t.value()); } }) }}
                                        />
                                    </label>
                                    <label class="text-sm">
                                        <span class="font-mono text-xs text-[var(--muted)]">{ "邮箱" }</span>
                                        <input
                                            type="email"
                                            placeholder="you@example.com"
                                            class={ic}
                                            value={(*wish_email).clone()}
                                            required=true
                                            oninput={{ let s = wish_email.clone(); Callback::from(move |e: InputEvent| { if let Some(t) = e.target_dyn_into::<HtmlInputElement>() { s.set(t.value()); } }) }}
                                        />
                                    </label>
                                </div>
                                <label class="text-sm">
                                    <span class="font-mono text-xs text-[var(--muted)]">{ "缘由" }</span>
                                    <textarea
                                        rows="3"
                                        placeholder="用途和需求量说明"
                                        class={ic_mono_xs}
                                        value={(*wish_reason).clone()}
                                        required=true
                                        oninput={{ let s = wish_reason.clone(); Callback::from(move |e: InputEvent| { if let Some(t) = e.target_dyn_into::<HtmlTextAreaElement>() { s.set(t.value()); } }) }}
                                    />
                                </label>
                                <div class="flex justify-end pt-1">
                                    <button type="submit" class={primary_btn_class} disabled={*wish_submitting}>
                                        <i aria-hidden="true" class={classes!("fas", if *wish_submitting { "fa-spinner animate-spin" } else { "fa-paper-plane" })} />
                                        <span>{ if *wish_submitting { "提交中..." } else { "提交" } }</span>
                                    </button>
                                </div>
                                if let Some((msg, is_err)) = (*wish_feedback).clone() {
                                    if is_err {
                                        <div role="alert" class={modal_error_class}>{ msg }</div>
                                    }
                                }
                            </fieldset>
                        </form>
                    </div>
                </div>
            }

            // Modal: Sponsor
            if *active_modal == ActiveModal::Sponsor {
                <div
                    class={modal_overlay_class}
                    role="dialog"
                    aria-label="赞助站点"
                    aria-modal="true"
                    onclick={close_modal.clone()}
                >
                    <div
                        class={modal_card_class}
                        onclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
                    >
                        <div class="flex items-center justify-between gap-3">
                            <h2 class="m-0 font-serif text-xl font-normal text-[var(--text)]">{ "请站长喝杯咖啡" }</h2>
                            <button
                                type="button"
                                aria-label="关闭"
                                class={secondary_btn_class}
                                onclick={close_modal.clone()}
                            >
                                <i aria-hidden="true" class="fas fa-xmark" />
                            </button>
                        </div>
                        <p class="m-0 mt-2 text-sm leading-relaxed text-[var(--muted)]">
                            { "这是一个公益站点，服务器和带宽都需要持续投入。一杯咖啡的支持就能帮站长分担运维成本，让大家继续免费用下去。" }
                        </p>
                        <p class="m-0 mt-2 font-mono text-[11px] text-[var(--muted)]">
                            { "填写邮箱 → 收到付款说明 → 付款后回复邮件 → 上墙" }
                        </p>
                        <form onsubmit={on_submit_sponsor}>
                            <fieldset class="mt-4 grid min-w-0 gap-3" disabled={*sponsor_submitting}>
                                <div class="grid gap-3 sm:grid-cols-2">
                                    <label class="text-sm">
                                        <span class="font-mono text-xs text-[var(--muted)]">{ "邮箱" }</span>
                                        <input
                                            type="email"
                                            placeholder="you@example.com"
                                            class={ic}
                                            value={(*sponsor_email).clone()}
                                            required=true
                                            oninput={{ let s = sponsor_email.clone(); Callback::from(move |e: InputEvent| { if let Some(t) = e.target_dyn_into::<HtmlInputElement>() { s.set(t.value()); } }) }}
                                        />
                                    </label>
                                    <label class="text-sm">
                                        <span class="font-mono text-xs text-[var(--muted)]">{ "名字（可选）" }</span>
                                        <input
                                            type="text"
                                            placeholder="显示名字"
                                            class={ic}
                                            value={(*sponsor_display_name).clone()}
                                            oninput={{ let s = sponsor_display_name.clone(); Callback::from(move |e: InputEvent| { if let Some(t) = e.target_dyn_into::<HtmlInputElement>() { s.set(t.value()); } }) }}
                                        />
                                    </label>
                                </div>
                                <label class="text-sm">
                                    <span class="font-mono text-xs text-[var(--muted)]">{ "GitHub ID（可选）" }</span>
                                    <input
                                        type="text"
                                        placeholder="ackingliu"
                                        class={ic}
                                        value={(*sponsor_github_id).clone()}
                                        oninput={{ let s = sponsor_github_id.clone(); Callback::from(move |e: InputEvent| { if let Some(t) = e.target_dyn_into::<HtmlInputElement>() { s.set(t.value()); } }) }}
                                    />
                                </label>
                                <label class="text-sm">
                                    <span class="font-mono text-xs text-[var(--muted)]">{ "留言" }</span>
                                    <textarea
                                        rows="3"
                                        placeholder="想对站点说的话"
                                        class={ic_mono_xs}
                                        value={(*sponsor_message).clone()}
                                        required=true
                                        oninput={{ let s = sponsor_message.clone(); Callback::from(move |e: InputEvent| { if let Some(t) = e.target_dyn_into::<HtmlTextAreaElement>() { s.set(t.value()); } }) }}
                                    />
                                </label>
                                <div class="flex items-center justify-between gap-3 pt-1">
                                    <span class="font-mono text-[11px] text-[var(--muted)]">{ "邮箱不会公开" }</span>
                                    <button type="submit" class={primary_btn_class} disabled={*sponsor_submitting}>
                                        <i aria-hidden="true" class={classes!("fas", if *sponsor_submitting { "fa-spinner animate-spin" } else { "fa-mug-hot" })} />
                                        <span>{ if *sponsor_submitting { "提交中..." } else { "提交" } }</span>
                                    </button>
                                </div>
                                if let Some((msg, is_err)) = (*sponsor_feedback).clone() {
                                    if is_err {
                                        <div role="alert" class={modal_error_class}>{ msg }</div>
                                    }
                                }
                            </fieldset>
                        </form>
                    </div>
                </div>
            }

            // Warm Floating Toast
            if let Some((message, is_error)) = (*toast).clone() {
                <div class={classes!(
                    "fixed",
                    "bottom-5",
                    "right-5",
                    "z-[90]",
                    "inline-flex",
                    "items-center",
                    "gap-2",
                    "rounded-[10px]",
                    "border",
                    "bg-[var(--surface)]",
                    "px-4",
                    "py-2.5",
                    "font-mono",
                    "text-xs",
                    "shadow-[var(--shadow-lg)]",
                    if is_error {
                        "border-[var(--err,#B8443A)]/40 text-[var(--err,#B8443A)]"
                    } else {
                        "border-[var(--border-strong,var(--border))] text-[var(--text)]"
                    }
                )}>
                    <span class={classes!(
                        "h-2",
                        "w-2",
                        "rounded-full",
                        if is_error { "bg-[var(--err,#B8443A)]" } else { "bg-[var(--ok,#4E7A51)]" }
                    )} />
                    <span>{ message }</span>
                </div>
            }
        </main>
    }
}
