//! Catalog cards, scene-aware search and the chapter player share one timeline.

mod journal;
mod player;
use std::future::Future;

pub(crate) use journal::VideoJournal;
pub(crate) use player::VideoPlayer;
use serde::{Deserialize, Serialize};
use static_flow_shared::video::{VideoHit, VideoInfo, VideoPage, VideoSearchMode};
use wasm_bindgen_futures::spawn_local;
use web_sys::{AbortController, AbortSignal, HtmlInputElement};
use yew::prelude::*;
use yew_router::prelude::*;

use crate::{api::video as api, config::route_path, router::Route};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct TimeQuery {
    pub t: f64,
}

pub(super) fn search_href(keyword: &str) -> String {
    route_path(&format!("/search?mode=video&q={}", urlencoding::encode(keyword)))
}

pub(crate) fn time(ms: u32) -> String {
    let secs = ms / 1000;
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

// Abort the HTTP request and suppress stale completions when the query or
// active release changes. Only the newest key can render a result.
#[hook]
fn use_request<K, T, F, Fut>(key: K, load: F) -> Option<Result<T, String>>
where
    K: 'static + Clone + PartialEq,
    T: 'static + Clone,
    F: 'static + FnOnce(K, AbortSignal) -> Fut,
    Fut: 'static + Future<Output = Result<T, String>>,
{
    let result = use_state(|| None::<(K, Result<T, String>)>);
    {
        let result = result.clone();
        use_effect_with(key.clone(), move |key| {
            let controller = AbortController::new().ok();
            let key = key.clone();
            if let Some(ref ctrl) = controller {
                let signal = ctrl.signal();
                spawn_local(async move {
                    let response = load(key.clone(), signal.clone()).await;
                    if !signal.aborted() {
                        result.set(Some((key, response)));
                    }
                });
            } else {
                result.set(Some((key, Err("浏览器无法发起请求。".into()))));
            }
            move || {
                if let Some(ctrl) = controller {
                    ctrl.abort();
                }
            }
        });
    }
    result
        .as_ref()
        .filter(|(k, _)| k == &key)
        .map(|(_, v)| v.clone())
}

fn notice(message: &str) -> Html {
    html! { <p class="film-notice" role="status">{message.to_owned()}</p> }
}

fn card(info: &VideoInfo, hit: Option<&VideoHit>) -> Html {
    let start = hit.map_or(0, |hit| hit.at_ms);
    let chapter = hit.and_then(|h| h.chapter.as_ref());
    let title = info.title.clone();
    let target = Route::VideoPlayer {
        id: info.id.clone(),
    };
    let query = (start > 0).then_some(TimeQuery {
        t: f64::from(start) / 1000.0,
    });
    html! {
        <article class="film-card">
            <Link<Route,TimeQuery> to={target.clone()} query={query.clone()} classes="film-poster">
                <img src={api::url(&info.id,"poster")} alt={format!("《{title}》海报")} loading="lazy"
                     width={info.width.to_string()} height={info.height.to_string()} />
                <span class="film-duration">{time(info.duration_ms)}</span>
            </Link<Route,TimeQuery>>
            <div class="film-caption">
                <div class="film-byline">
                    <time datetime={info.published_on.clone()}>{info.published_on.replace('-',".")}</time>
                    <span>{format!("{}p",info.height)}</span>
                    if let Some(tag) = info.tags.first() { <span>{tag.clone()}</span> }
                </div>
                <h2><Link<Route,TimeQuery> to={target.clone()} query={query.clone()}>{title}</Link<Route,TimeQuery>></h2>
                if let Some(scene) = chapter {
                    <div class="film-match">
                        <strong>{format!("{}　{}",time(start),scene.title)}</strong>
                        if let Some(line) = scene.lines.iter().find(|l|l.start_ms==start) {
                            <p>{line.zh.clone()}<br/><span lang="ja">{line.ja.clone()}</span></p>
                        } else {
                            <p>{scene.summary.clone()}</p>
                        }
                    </div>
                } else {
                    <p>{info.synopsis.clone()}</p>
                }
                <div class="film-actions">
                <Link<Route,TimeQuery> to={target} query={query} classes="film-play">
                    <span aria-hidden="true">{"▶"}</span>
                    {if start>0 {format!("从 {} 播放",time(start))} else {"观看影片".to_owned()}}
                </Link<Route,TimeQuery>>
                {journal::journal_link(&info.id)}
                </div>
            </div>
        </article>
    }
}

#[function_component(VideoLibrary)]
pub(crate) fn video_library() -> Html {
    const LIMIT: usize = 12;
    let offset = use_state(|| 0_usize);
    let page = use_request(*offset, |offset, signal| async move {
        api::list(offset, LIMIT, Some(&signal)).await
    });
    let search = use_node_ref();
    let onsubmit = {
        let search = search.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            if let Some(field) = search.cast::<HtmlInputElement>() {
                let text = field.value();
                if !text.trim().is_empty() {
                    crate::navigation_context::navigate_spa_to(&search_href(text.trim()));
                }
            }
        })
    };
    html! {
        <section class="film-library">
            <header class="film-heading">
                <div>
                    <div class="sf-eyebrow">{"FILMS"}</div>
                    <h1>{"视频"}</h1>
                </div>
                <form role="search" {onsubmit}>
                    <input ref={search} type="search" name="q" placeholder="搜片名、场景或一句对白" aria-label="搜索视频" maxlength="128" required=true />
                    <button type="submit" aria-label="搜索视频">
                        <svg viewBox="0 0 24 24" width="21" height="21" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true">
                            <circle cx="10.5" cy="10.5" r="7.5"/><path d="m16 16 5 5"/>
                        </svg>
                    </button>
                </form>
            </header>
            { match page {
                None => notice("正在读取影片…"),
                Some(Err(error)) => notice(&error),
                Some(Ok(VideoPage{items,total})) => {
                    let prev = {let offset=offset.clone();Callback::from(move |_|offset.set(offset.saturating_sub(LIMIT)))};
                    let next = {let offset=offset.clone();Callback::from(move |_|offset.set(*offset+LIMIT))};
                    html!{<>
                        if total==0 { {notice("暂时还没有发布影片。")} }
                        <div class="film-stack">{ for items.iter().map(|video|card(video,None)) }</div>
                        if total>LIMIT {
                            <nav aria-label="影片翻页" class="film-pages">
                                <button type="button" disabled={*offset==0} onclick={prev}>{"上一页"}</button>
                                <span>{format!("{} / {}",*offset/LIMIT+1,total.div_ceil(LIMIT))}</span>
                                <button type="button" disabled={*offset+LIMIT>=total} onclick={next}>{"下一页"}</button>
                            </nav>
                        }
                    </>}
                }
            }}
        </section>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct ResultsProps {
    pub query: String,
}

#[function_component(VideoResults)]
pub(crate) fn video_results(props: &ResultsProps) -> Html {
    use VideoSearchMode::{Hybrid, Keyword, Semantic};
    let mode = use_state(|| Hybrid);
    let query = props.query.trim().to_owned();
    let hits = use_request((query.clone(), *mode), |(text, mode), signal| async move {
        if text.is_empty() {
            return Ok(vec![]);
        }
        api::search(&text, mode, 24, Some(&signal)).await
    });
    html! {
        <section class="film-results">
            <div class="film-filters" role="group" aria-label="视频搜索方式">
                {for [(Hybrid,"混合"),(Keyword,"关键词"),(Semantic,"语义")].into_iter().map(|(value,label)| {
                    let onclick = {let mode = mode.clone();Callback::from(move |_|mode.set(value))};
                    html!{<button type="button" aria-pressed={(*mode==value).to_string()} {onclick}>{label}</button>}
                })}
                <Link<Route> to={Route::MediaVideo}>{"浏览全部影片 →"}</Link<Route>>
            </div>
            if !query.is_empty() {
                {match hits {
                    None=>notice("正在查找片段…"),
                    Some(Err(error))=>notice(&error),
                    Some(Ok(items)) if items.is_empty()=>notice("没有匹配的片段。试试片名、场景或更短的对白。"),
                    Some(Ok(items))=> html!{<div class="film-stack">{for items.iter().map(|hit|card(&hit.video,Some(hit)))}</div>},
                }}
            }
        </section>
    }
}
