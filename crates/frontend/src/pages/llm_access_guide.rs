//! Interactive, stateless API examples. Credentials stay outside the browser.

use yew::prelude::*;
use yew_router::prelude::Link;

use crate::{
    api::API_BASE, components::copy_button::CopyButton,
    pages::llm_access_shared::resolved_public_url, router::Route,
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Protocol {
    Responses,
    Messages,
}

impl Protocol {
    fn title(self) -> &'static str {
        match self {
            Self::Responses => "Responses",
            Self::Messages => "Messages",
        }
    }

    fn endpoint(self) -> &'static str {
        match self {
            Self::Responses => "responses",
            Self::Messages => "messages",
        }
    }

    fn example(self, base: &str, stream: bool) -> String {
        let (auth, body) = match self {
            Self::Responses => (
                r#"-H "Authorization: Bearer $KIRO_API_KEY""#,
                serde_json::json!({
                    "model": "claude-sonnet-4-6",
                    "input": "用一句话介绍 Rust。",
                    "max_output_tokens": 256,
                    "store": false,
                    "stream": stream,
                }),
            ),
            Self::Messages => (
                "-H \"x-api-key: $KIRO_API_KEY\" \\\n  -H 'anthropic-version: 2023-06-01'",
                serde_json::json!({
                    "model": "claude-sonnet-4-6",
                    "messages": [{"role": "user", "content": "用一句话介绍 Rust。"}],
                    "max_tokens": 256,
                    "stream": stream,
                }),
            ),
        };
        let flags = if stream { " -N" } else { "" };
        format!(
            "curl{flags} '{base}/{}' \\\n  {auth} \\\n  -H 'Content-Type: application/json' \\\n  \
             -d '{body:#}'",
            self.endpoint()
        )
    }
}

#[derive(Properties, PartialEq)]
pub(super) struct ProtocolPickerProps {
    pub selected: Protocol,
    pub on_select: Callback<Protocol>,
}

#[function_component(ProtocolPicker)]
pub(super) fn protocol_picker(props: &ProtocolPickerProps) -> Html {
    html! {
        <div class="flex gap-1 rounded-lg bg-[var(--surface-alt)] p-1" role="group" aria-label="请求协议">
            {for [Protocol::Responses, Protocol::Messages].into_iter().map(|option| {
                let selected = option == props.selected;
                let on_select = props.on_select.clone();
                html! {
                    <button type="button" aria-pressed={selected.to_string()}
                        class={classes!("rounded-md","px-3","py-2","font-mono","text-xs","sm:text-sm","transition-colors",
                          if selected {"bg-[var(--primary)] text-white"} else {"text-[var(--muted)] hover:text-[var(--text)]"})}
                        onclick={Callback::from(move |_| on_select.emit(option))}>{ option.title() }</button>
                }
            })}
        </div>
    }
}

pub(super) fn command_block(name: &'static str, command: String, label: &'static str) -> Html {
    html! {
        <div class="mt-5 rounded-lg bg-[var(--surface-alt)] p-4">
            <div class="mb-2 flex items-center justify-between">
                <span class="font-mono text-xs text-[var(--muted)]">{name}</span>
                <CopyButton text={command.clone()} title={label} />
            </div>
            <pre class="m-0 overflow-x-auto whitespace-pre font-mono text-xs leading-6 sm:text-sm" tabindex="0" aria-label={name}><code>{ command }</code></pre>
        </div>
    }
}

#[function_component(LlmAccessGuidePage)]
pub fn llm_access_guide_page() -> Html {
    let protocol = use_state(|| Protocol::Responses);
    let on_select = {
        let protocol = protocol.clone();
        Callback::from(move |next| protocol.set(next))
    };
    let streaming = use_state(|| false);
    let base = resolved_public_url(&format!("{}/llm-gateway/v1", API_BASE.trim_end_matches('/')));
    let sample = protocol.example(&base, *streaming);
    let endpoint = format!("{base}/{}", protocol.endpoint());
    let stream_toggle = {
        let streaming = streaming.clone();
        Callback::from(move |_| streaming.set(!*streaming))
    };
    let result = match (*protocol, *streaming) {
        (Protocol::Responses, false) => {
            "从 output 数组中找到 message，读取 content 中类型为 output_text 的文本。"
        },
        (Protocol::Responses, true) => {
            "按顺序拼接 response.output_text.delta 的 delta 字段，收到 response.completed \
             后结束。遇到 response.failed 或 response.incomplete 时检查返回的错误或中断原因。"
        },
        (Protocol::Messages, false) => "读取 content 中类型为 text 的文本块，并检查 stop_reason。",
        (Protocol::Messages, true) => {
            "读取 content_block_delta 事件中的 delta.text，收到 message_stop 后结束。"
        },
    };
    html! {
        <main class="mx-auto max-w-4xl px-4 py-10 text-[var(--text)] sm:px-6">
            <nav class="flex flex-wrap gap-5 text-sm text-[var(--primary)]">
                <Link<Route> to={Route::LlmAccess}>{ "← 密钥与用量" }</Link<Route>>
                <Link<Route> to={Route::KiroAccess}>{ "客户端配置" }</Link<Route>>
                <Link<Route> to={Route::LlmAccessUsage}>{ "查询用量" }</Link<Route>>
            </nav>
            <header class="my-8">
                <span class="font-mono text-xs tracking-widest text-[var(--primary)]">{ "KIRO / API" }</span>
                <h1 class="mt-2 font-serif text-3xl font-normal">{ "发送第一条请求" }</h1>
                <p class="mt-3 text-sm leading-7 text-[var(--muted)]">
                    { "先把密钥保存到本机环境变量 " }<code>{ "KIRO_API_KEY" }</code>
                    { "。选择协议后，复制下面的命令到终端运行。示例不会在浏览器里发送请求。" }
                </p>
            </header>
            <section class="overflow-hidden rounded-xl border border-[var(--border)] bg-[var(--surface)]">
                <div class="flex flex-wrap items-center justify-between gap-4 border-b border-[var(--border)] p-4">
                    <ProtocolPicker selected={*protocol} on_select={on_select} />
                    <label class="flex cursor-pointer items-center gap-2 text-sm">
                        <input type="checkbox" checked={*streaming} onchange={stream_toggle} />
                        { "流式输出" }
                    </label>
                </div>
                <div class="p-5">
                    <div class="flex items-center gap-3">
                        <span class="rounded bg-[var(--surface-alt)] px-2 py-1 font-mono text-xs text-[var(--primary)]">{ "POST" }</span>
                        <code class="min-w-0 flex-1 break-all text-sm">{ endpoint.clone() }</code>
                        <CopyButton text={endpoint} title="复制接口地址" />
                    </div>
                    {command_block("cURL", sample, "复制完整请求")}
                    <div aria-live="polite" class="mt-5 break-words text-sm leading-7">
                        <strong>{ "读取结果" }</strong><p>{result}</p>
                        if *protocol == Protocol::Responses {
                            <p class="mt-3 text-[var(--muted)]">{ "当前使用无状态模式。多轮对话请在 input 中传入历史消息，保持 store 为 false。暂不支持 previous_response_id 和后台任务。" }</p>
                        }
                    </div>
                </div>
            </section>
            <section class="mt-6 text-sm leading-7">
                <h2 class="font-serif text-xl font-normal">{ "选择模型" }</h2>
                <p class="text-[var(--muted)]">{ "查询公开模型列表，用返回的 id 替换示例里的 model。实际可用模型取决于密钥配置。" }</p>
                <div class="mt-2 flex items-center justify-between gap-3 rounded-lg border border-[var(--border)] p-4">
                    {{let command=format!("curl '{base}/models'");
                    html!{<><code class="break-all">{ command.clone() }</code><CopyButton text={command} title="复制模型查询命令" /></>}}}
                </div>
            </section>
        </main>
    }
}
