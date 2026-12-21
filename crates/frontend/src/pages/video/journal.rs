//! The article body is reviewed HTML from the checkout. Catalog text and
//! search responses never enter this template as markup.
use static_flow_shared::video::Video;
use wasm_bindgen::prelude::*;
use web_sys::HtmlElement;
use yew::prelude::*;
use yew_router::prelude::*;

use super::{api, notice, use_request};
use crate::{
    music_context::{MusicAction, MusicPlayerContext},
    router::Route,
};

struct Journal {
    html: &'static str,
    cuts: &'static str,
    // Chapter numbers follow the one-based numbering in the edit list.
    picks: &'static [usize],
}

fn journal(id: &str) -> Option<Journal> {
    match id {
        "three-days-of-happiness" => Some(Journal {
            picks: &[4, 8, 14, 19, 22],
            html: include_str!(
                "../../../../../video/works/three-days-of-happiness/production.html"
            ),
            cuts: include_str!("../../../../../video/works/three-days-of-happiness/cuts.csv"),
        }),
        _ => None,
    }
}

pub(super) fn picks(id: &str) -> Option<&'static [usize]> {
    journal(id)
        .map(|work| work.picks)
        .filter(|picks| !picks.is_empty())
}

pub(super) fn journal_link(id: &str) -> Html {
    if journal(id).is_none() {
        return Html::default();
    }
    html! {
        <Link<Route> to={Route::VideoJournal { id: id.to_owned() }} classes="film-journal-link">
            {"制作实录"}<span aria-hidden="true">{" ↗"}</span>
        </Link<Route>>
    }
}

#[wasm_bindgen(module = "/src/pages/video/journal.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = mountJournal)]
    fn mount_journal(
        element: &HtmlElement,
        article: &str,
        release: &str,
        cuts: &str,
        source: &str,
        poster: &str,
        sheet: &str,
    ) -> Result<(), JsValue>;
}

#[derive(Properties, PartialEq)]
pub(crate) struct JournalProps {
    pub id: String,
}

#[function_component(VideoJournal)]
pub(crate) fn video_journal(props: &JournalProps) -> Html {
    let detail = use_request(props.id.clone(), |id, signal| async move {
        if journal(&id).is_none() {
            return Err("这部影片尚未发布制作实录。".to_owned());
        }
        api::detail(&id, Some(&signal)).await
    });
    html! {
        <section class="film-journal">
            <Link<Route> classes="film-back" to={Route::VideoPlayer {id:props.id.clone()}}>
                {"←　返回影片"}
            </Link<Route>>
            {match detail {
                None => notice("正在读取制作实录…"),
                Some(Err(reason))=>notice(&reason),
                Some(Ok(video)) => html!{ <Article {video}/> },
            }}
        </section>
    }
}

#[derive(Properties, PartialEq)]
struct ArticleProps {
    video: Video,
}

#[function_component(Article)]
fn article(props: &ArticleProps) -> Html {
    let host = use_node_ref();
    let failed = use_state(|| false);
    let music = use_context::<MusicPlayerContext>();
    {
        let host = host.clone();
        let failed = failed.clone();
        use_effect_with(props.video.clone(), move |video| {
            crate::seo::apply_video_journal_seo(&video.info);
            let element = host.cast::<HtmlElement>();
            let id = &video.info.id;
            if let (Some(root), Some(page), Ok(release)) =
                (element.as_ref(), journal(id), serde_json::to_string(video))
            {
                if mount_journal(
                    root,
                    page.html,
                    &release,
                    page.cuts,
                    &api::url(id, "stream"),
                    &api::url(id, "poster"),
                    &api::url(id, "storyboard"),
                )
                .is_err()
                {
                    failed.set(true);
                }
            } else {
                failed.set(true);
            }
            move || {
                if let Some(root) = element {
                    if let Ok(Some(node)) = root.query_selector("video") {
                        if let Some(player) = node.dyn_ref::<web_sys::HtmlVideoElement>() {
                            let _ = player.pause();
                        }
                    }
                    root.set_text_content(None);
                }
            }
        });
    }
    let onplay = Callback::from(move |_: Event| {
        if let Some(ctx) = &music {
            if ctx.playing {
                ctx.dispatch(MusicAction::Pause);
            }
        }
    });
    html! {
        <>
            if *failed { {notice("制作实录加载失败，请刷新后重试。")} }
            <div ref={host} {onplay}/>
        </>
    }
}
