//! Inline clipboard control shared by public instructions and admin tables.

use gloo_timers::callback::Timeout;
use wasm_bindgen::prelude::*;
use yew::prelude::*;

#[wasm_bindgen(inline_js = r#"
export async function sf_copy_text(text) {
    await navigator.clipboard.writeText(text);
}
"#)]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn sf_copy_text(text: &str) -> Result<JsValue, JsValue>;
}

/// Report whether the browser accepted the clipboard write.
pub(crate) async fn copy_to_clipboard(text: &str) -> bool {
    sf_copy_text(text).await.is_ok()
}

/// Props for [`CopyButton`].
#[derive(Properties, PartialEq)]
pub struct CopyButtonProps {
    /// Text written to the clipboard on click.
    pub text: AttrValue,
    /// Extra classes merged onto the button.
    #[prop_or_default]
    pub class: Classes,
    /// Tooltip / accessible label.
    #[prop_or(AttrValue::Static("复制"))]
    pub title: AttrValue,
}

#[derive(Default)]
struct CopyFeedback {
    attempt: u64,
    reset: Option<Timeout>,
}

impl CopyFeedback {
    // A browser permission prompt can outlive the value or a later click.
    fn invalidate(&mut self) -> u64 {
        self.reset = None;
        self.attempt = self.attempt.wrapping_add(1);
        self.attempt
    }
}

/// Inline copy button that flips to a checkmark for ~1.2s after copying.
#[function_component(CopyButton)]
pub fn copy_button(props: &CopyButtonProps) -> Html {
    let copied = use_state(|| None);
    let feedback = use_mut_ref(CopyFeedback::default);
    {
        let copied = copied.clone();
        let feedback = feedback.clone();
        use_effect_with(props.text.clone(), move |_| {
            copied.set(None);
            move || {
                feedback.borrow_mut().invalidate();
            }
        });
    }
    let onclick = {
        let text = props.text.clone();
        let copied = copied.clone();
        Callback::from(move |_: MouseEvent| {
            let (text, copied, feedback) = (text.clone(), copied.clone(), feedback.clone());
            let attempt = feedback.borrow_mut().invalidate();
            copied.set(None);
            wasm_bindgen_futures::spawn_local(async move {
                let success = copy_to_clipboard(&text).await;
                if feedback.borrow().attempt != attempt {
                    return;
                }
                copied.set(Some(success));
                let delay = if success { 1_200 } else { 3_500 };
                feedback.borrow_mut().reset = Some(Timeout::new(delay, move || {
                    copied.set(None);
                }));
            });
        })
    };
    let (icon, label) = match *copied {
        None => ("fa-copy", props.title.clone()),
        Some(true) => ("fa-check", AttrValue::Static("已复制")),
        Some(false) => ("fa-circle-exclamation", AttrValue::Static("复制失败，请手动选择文本")),
    };
    html! {
        <button
            type="button"
            class={classes!(
                "btn-copy-inline",
                props.class.clone(),
                (*copied == Some(true)).then_some("btn-copy-inline--done"),
                (*copied == Some(false)).then_some("btn-copy-inline--failed")
            )}
            onclick={onclick}
            title={label.clone()}
            aria-label={label}
        >
            <i class={classes!("fas", icon)} aria-hidden="true"></i>
            if *copied == Some(false) {
                <span role="status" class="text-xs">{"请手动复制"}</span>
            }
        </button>
    }
}
