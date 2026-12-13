//! Client configuration for the two Kiro request formats.

use yew::prelude::*;
use yew_router::prelude::Link;

use super::{
    llm_access_guide::{command_block, Protocol, ProtocolPicker},
    llm_access_shared::{format_ms, resolved_public_url, PendingFetch},
};
use crate::{
    api::{fetch_kiro_access, KiroAccessResponse},
    components::copy_button::CopyButton,
    router::Route,
};

enum ClientSettings {
    Loading,
    Unavailable,
    Ready(KiroAccessResponse),
}

impl ClientSettings {
    fn from_access(result: Result<KiroAccessResponse, String>) -> Self {
        let Ok(value) = result else { return Self::Unavailable };
        // Shell snippets quote the URL as a single literal argument.
        let url = value.base_url.trim_end_matches('/');
        if url.is_empty()
            || url.contains(['\'', '\n', '\r'])
            || !(url.starts_with('/') || url.starts_with("https://") || url.starts_with("http://"))
        {
            return Self::Unavailable;
        }
        Self::Ready(value)
    }
}

fn client_settings(access: &KiroAccessResponse, protocol: Protocol) -> Html {
    let gateway = resolved_public_url(access.base_url.trim_end_matches('/'));
    let (title, note, base, command) = match protocol {
        Protocol::Responses => {
            let base = format!("{gateway}/v1");
            let command = format!(
                r#"export OPENAI_BASE_URL='{base}'
export OPENAI_API_KEY="$KIRO_API_KEY"

python3 - <<'PY'
from openai import OpenAI

reply = OpenAI().responses.create(
    model="claude-sonnet-4-6",
    input="用一句话介绍 Rust。",
    store=False,
)
print(reply.output_text)
PY"#
            );
            (
                "OpenAI Python SDK",
                "使用支持 Responses 的 openai 包。Base URL 包含 /v1，SDK 会补上 \
                 /responses。多轮请求请把历史消息放入 input。",
                base,
                command,
            )
        },
        Protocol::Messages => {
            let command = format!(
                r#"export ANTHROPIC_BASE_URL='{gateway}'
export ANTHROPIC_AUTH_TOKEN="$KIRO_API_KEY"
claude"#
            );
            (
                "Claude Code",
                "Claude Code 会自动补上 /v1/messages。把下面的网关根地址写入 \
                 ANTHROPIC_BASE_URL，末尾无需再加 /v1。",
                gateway,
                command,
            )
        },
    };

    html! {
        <div class="min-w-0 p-5" aria-live="polite">
            <h2 class="font-serif text-xl font-normal">{title}</h2>
            <p class="mt-2 break-words text-sm leading-7 text-[var(--muted)]">{note}</p>
            <div class="mt-4 flex flex-wrap items-center gap-3">
                <span class="font-mono text-xs text-[var(--muted)]">{"Base URL"}</span>
                <code class="min-w-0 flex-1 break-all text-sm">{base.clone()}</code>
                <CopyButton text={base} title="复制客户端地址" />
            </div>
            {command_block("Shell", command, "复制客户端配置")}
            <p class="mt-5 text-xs leading-6 text-[var(--muted)]">
                {format!("密钥验证缓存 {} 秒", access.auth_cache_ttl_seconds)}
                if access.generated_at > 0 {
                    {format!(" · 更新于 {}", format_ms(access.generated_at))}
                }
            </p>
        </div>
    }
}

/// Load public settings before offering any copyable command.
#[function_component(KiroAccessPage)]
pub fn kiro_access_page() -> Html {
    let protocol = use_state(|| Protocol::Responses);
    let on_select = {
        let protocol = protocol.clone();
        Callback::from(move |next| protocol.set(next))
    };
    let access = use_state(|| ClientSettings::Loading);
    let reload = {
        let pending = use_mut_ref(PendingFetch::default);
        let access = access.clone();
        Callback::from(move |()| {
            access.set(ClientSettings::Loading);
            let access = access.clone();
            pending
                .borrow_mut()
                .start(fetch_kiro_access, move |result| {
                    access.set(ClientSettings::from_access(result));
            });
        })
    };
    {
        let reload = reload.clone();
        use_effect_with((), move |_| reload.emit(()));
    }
    let reload = reload.reform(|_: MouseEvent| ());
    html! {
        <main class="mx-auto max-w-4xl px-4 py-10 text-[var(--text)] sm:px-6">
            <nav class="flex flex-wrap gap-5 text-sm text-[var(--primary)]">
                <Link<Route> to={Route::LlmAccess}>{"← 密钥与用量"}</Link<Route>>
                <Link<Route> to={Route::LlmAccessGuide}>{"cURL 请求示例"}</Link<Route>>
                <Link<Route> to={Route::LlmAccessUsage}>{"查询用量"}</Link<Route>>
            </nav>
            <header class="my-8">
                <span class="font-mono text-xs tracking-widest text-[var(--primary)]">{"KIRO / CLIENT"}</span>
                <h1 class="mt-2 font-serif text-3xl font-normal">{"Kiro 客户端配置"}</h1>
                <p class="mt-3 text-sm leading-7 text-[var(--muted)]">
                    {"先在本机设置环境变量 "}<code>{"KIRO_API_KEY"}</code>
                    {"。选好协议后，在同一个终端运行对应命令。"}
                </p>
            </header>
            <section class="overflow-hidden rounded-xl border border-[var(--border)] bg-[var(--surface)]">
                <div class="flex flex-wrap items-center justify-between gap-4 border-b border-[var(--border)] p-4">
                    <ProtocolPicker selected={*protocol} on_select={on_select} />
                    <button type="button" disabled={matches!(*access, ClientSettings::Loading)} onclick={reload}
                        class="rounded-md px-3 py-2 text-sm text-[var(--primary)] hover:bg-[var(--surface-alt)] disabled:opacity-50">
                        {if matches!(*access, ClientSettings::Unavailable) { "重试" } else { "刷新配置" }}
                    </button>
                </div>
                {match &*access {
                    ClientSettings::Loading => html!{ <p role="status" class="p-5 text-sm">{"正在加载客户端配置…"}</p> },
                    ClientSettings::Unavailable => html!{ <p role="alert" class="p-5 text-sm">{"暂时无法获取接入地址，请重试。"}</p> },
                    ClientSettings::Ready(settings) => client_settings(settings, *protocol),
                }}
            </section>
        </main>
    }
}
