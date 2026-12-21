use static_flow_shared::video::{Video, VideoChapter};
use web_sys::{HtmlElement, HtmlVideoElement};
use yew::prelude::*;
use yew_router::prelude::*;

use super::{api, notice, route_path, time, use_request, TimeQuery};
use crate::{
    components::copy_button::CopyButton,
    music_context::{MusicAction, MusicPlayerContext},
    router::Route,
};

#[derive(Properties, PartialEq)]
pub(crate) struct PlayerProps {
    pub id: String,
}

#[function_component(VideoPlayer)]
pub(crate) fn video_player(props: &PlayerProps) -> Html {
    let wide = use_state(|| false);
    let toggle_width = {
        let wide = wide.clone();
        Callback::from(move |_| wide.set(!*wide))
    };
    let location = use_location();
    let start = location
        .and_then(|loc| loc.query::<TimeQuery>().ok())
        .filter(|q| q.t.is_finite() && q.t > 0.0)
        .map_or(0, |q| (q.t * 1000.0).round() as u32);
    let detail =
        use_request(
            props.id.clone(),
            |id, signal| async move { api::detail(&id, Some(&signal)).await },
        );
    html! {
        <section class={classes!("film-view",(*wide).then_some("film-wide"))}>
            <div class="film-toolbar">
                <Link<Route> classes="film-back" to={Route::MediaVideo}>{"←　全部影片"}</Link<Route>>
                if matches!(&detail, Some(Ok(_))) {
                    <button type="button" class="film-width" aria-pressed={(*wide).to_string()} onclick={toggle_width}>
                        <svg viewBox="0 0 24 24" width="19" height="19" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                            <rect x="2" y="5" width="20" height="14" rx="2"/>
                            if *wide { <path d="M16 5v14"/> }
                        </svg>
                        {if *wide {"显示章节"} else {"宽屏观看"}}
                    </button>
                }
            </div>
            {match detail {
                None => notice("正在读取影片…"),
                Some(Err(error))=>notice(&error),
                Some(Ok(video)) => html!{ <Screen key={start.to_string()} {video} {start} wide={*wide}/> },
            }}
        </section>
    }
}

#[derive(Properties, PartialEq)]
struct ScreenProps {
    video: Video,
    start: u32,
    wide: bool,
}

fn chapter_at(chapters: &[VideoChapter], time: u32) -> usize {
    chapters
        .partition_point(|scene| scene.start_ms <= time)
        .saturating_sub(1)
}

fn jump(player: &NodeRef, ms: u32) -> Callback<MouseEvent> {
    let node = player.clone();
    Callback::from(move |_| {
        if let Some(video) = node.cast::<HtmlVideoElement>() {
            video.set_current_time(f64::from(ms) / 1000.0);
            // This click is the user's playback gesture. If playback is
            // blocked, the native controls still work at the selected time.
            let _ = video.play();
        }
    })
}

pub(super) fn sheet_style(url: &str, index: usize, total: usize) -> String {
    let rows = total.div_ceil(4);
    let x = (index % 4) as f64 * 100.0 / 3.0;
    let y = (index / 4) as f64 * 100.0 / rows.saturating_sub(1).max(1) as f64;
    format!(
        "background-image:url(\"{url}\");background-size:400% {}%;background-position:{x}% {y}%",
        rows * 100
    )
}

fn chapter_link(id: &str, ms: u32) -> String {
    let origin = web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_default();
    let path = route_path(&format!("/media/video/{}", urlencoding::encode(id)));
    format!("{origin}{path}?t={:.3}", f64::from(ms) / 1000.0)
}

#[function_component(Screen)]
fn screen(props: &ScreenProps) -> Html {
    let video = &props.video;
    let info = &video.info;
    let id = &info.id;
    let start = if props.start < info.duration_ms { props.start } else { 0 };
    let player = use_node_ref();
    let rail = use_node_ref();
    let music = use_context::<MusicPlayerContext>();
    let failed = use_state(|| false);
    let current = use_state_eq(|| chapter_at(&video.chapters, start));
    let chapter = video.chapters.get(*current);
    let sheet = api::url(id, "storyboard");

    use_effect_with(info.clone(), |info| {
        crate::seo::apply_video_seo(info);
    });
    {
        let rail = rail.clone();
        use_effect_with((*current, props.wide), move |_| {
            // Scroll inside the list only. Do not move the page during
            // playback.
            if let Some(list) = rail.cast::<HtmlElement>() {
                if let Ok(Some(row)) = list.query_selector("[aria-current=true]") {
                    use wasm_bindgen::JsCast;
                    if let Some(row) = row.dyn_ref::<HtmlElement>() {
                        let left = row.offset_left();
                        let right = left + row.offset_width();
                        if left < list.scroll_left()
                            || right > list.scroll_left() + list.client_width()
                        {
                            list.set_scroll_left((left - list.client_width() / 3).max(0));
                        }
                        let top = row.offset_top();
                        let bottom = top + row.offset_height();
                        if top < list.scroll_top()
                            || bottom > list.scroll_top() + list.client_height()
                        {
                            list.set_scroll_top((top - list.client_height() / 3).max(0));
                        }
                    }
                }
            }
        });
    }
    let onloadedmetadata = Callback::from(move |e: Event| {
        if let Some(node) = e.target_dyn_into::<HtmlVideoElement>() {
            if start > 0 {
                node.set_current_time(f64::from(start) / 1000.0);
            }
        }
    });
    let ontimeupdate = {
        let starts = video
            .chapters
            .iter()
            .map(|scene| scene.start_ms)
            .collect::<Vec<_>>();
        let current = current.clone();
        Callback::from(move |e: Event| {
            if let Some(node) = e.target_dyn_into::<HtmlVideoElement>() {
                let ms = (node.current_time() * 1000.0).round() as u32;
                let index = starts.partition_point(|t| *t <= ms).saturating_sub(1);
                if *current != index {
                    current.set(index);
                }
            }
        })
    };
    let onplay = Callback::from(move |_: Event| {
        if let Some(ctx) = &music {
            if ctx.playing {
                ctx.dispatch(MusicAction::Pause);
            }
        }
    });
    let onerror = {
        let failed = failed.clone();
        Callback::from(move |_: Event| failed.set(true))
    };
    let playback = api::url(id, "stream");
    html! {
        <>
            <div class="film-stage">
                <div class="film-screen">
                    <video ref={player.clone()} src={playback.clone()} poster={api::url(id,"poster")}
                        controls=true playsinline=true preload="metadata" aria-label={info.title.clone()}
                        {onplay} {onloadedmetadata} {ontimeupdate} {onerror}>
                        {"浏览器无法播放此视频，可使用下方的 MP4 下载链接。"}
                    </video>
                </div>
                <aside class="film-scenes" aria-label="章节导航">
                    <div class="film-scene-count"><h2>{"章节"}</h2>
                        <span>{format!("{:02} / {:02}", *current+1,video.chapters.len())}</span>
                    </div>
                    <div ref={rail} class="film-rail">
                        {for video.chapters.iter().enumerate().map(|(index,scene)|html!{
                            <button type="button" key={scene.start_ms.to_string()} aria-current={(*current==index).to_string()}
                                onclick={jump(&player,scene.start_ms)}>
                                <span class="film-thumb" aria-hidden="true" style={sheet_style(&sheet,index,video.chapters.len())}/>
                                <span class="film-scene-title"><span>{scene.title.clone()}</span>
                                    <small>{time(scene.start_ms)}</small>
                                </span>
                            </button>
                        })}
                    </div>
                </aside>
            </div>
            if *failed { {notice("在线播放失败，请重试或下载 MP4。")} }
            <div class="film-details">
                <div class="film-about">
                    <div class="film-byline">
                        <time datetime={info.published_on.clone()}>{info.published_on.replace('-',".")}</time>
                        <span>{time(info.duration_ms)}</span><span>{format!("{} × {}", info.width,info.height)}</span>
                    </div>
                    <h1>{info.title.clone()}</h1>
                    <p>{info.synopsis.clone()}</p>
                    <div class="film-downloads">
                        {super::journal::journal_link(id)}
                        <a href={playback} download={format!("{id}.mp4")}>
                            <strong>{"↓ MP4"}</strong>
                            <span>{format!("{} · {:.0} MB",info.playback.label,info.playback.bytes as f64/1e6)}</span>
                        </a>
                        if let Some(archive)=&info.archive {
                            <a href={api::url(id,"archive")} download={format!("{id}.mov")}>
                                <strong>{"↓ MOV"}</strong>
                                <span>{format!("{} · {:.0} MB",archive.label,archive.bytes as f64/1e6)}</span>
                            </a>
                        }
                    </div>
                </div>
                if let Some(scene)=chapter {
                    <div class="film-current">
                        <div class="film-current-head">
                            <strong>{format!("{}　{}",time(scene.start_ms),scene.title)}</strong>
                            <CopyButton text={chapter_link(id,scene.start_ms)} title="复制本章链接" />
                        </div>
                        <p>{scene.summary.clone()}</p>
                        {for scene.lines.iter().map(|line| html!{
                            <button type="button" class="film-line" onclick={jump(&player,line.start_ms)}>
                                <time>{time(line.start_ms)}</time>
                                <span>{line.zh.clone()}<small lang="ja">{line.ja.clone()}</small></span>
                            </button>
                        })}
                    </div>
                }
            </div>
        </>
    }
}
