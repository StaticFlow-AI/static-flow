//! Public catalog requests share the same API origin as article and music
//! requests.

use static_flow_shared::video::{Video, VideoHit, VideoPage, VideoSearchMode};
use web_sys::AbortSignal;

pub(crate) fn url(id: &str, resource: &str) -> String {
    format!("{}/videos/{}/{}", super::API_BASE, urlencoding::encode(id), resource)
}

#[cfg(not(feature = "mock"))]
async fn request<T: serde::de::DeserializeOwned>(
    suffix: &str,
    signal: Option<&AbortSignal>,
) -> Result<T, String> {
    let url = format!("{}/videos{suffix}", super::API_BASE);
    let response = super::api_get(&url)
        .abort_signal(signal)
        .send()
        .await
        .map_err(|_| "无法连接视频库，请检查网络后重试。".to_owned())?;
    if response.status() == 404 {
        return Err("找不到这部影片。".into());
    }
    if !response.ok() {
        return Err(format!("视频库请求失败（HTTP {}）。", response.status()));
    }
    response
        .json()
        .await
        .map_err(|_| "视频资料格式有误。".to_owned())
}

pub(crate) async fn list(
    offset: usize,
    limit: usize,
    signal: Option<&AbortSignal>,
) -> Result<VideoPage, String> {
    #[cfg(feature = "mock")]
    {
        let _ = (offset, limit, signal);
        Ok(VideoPage {
            items: vec![],
            total: 0,
        })
    }
    #[cfg(not(feature = "mock"))]
    request(&format!("?offset={offset}&limit={limit}"), signal).await
}

pub(crate) async fn detail(id: &str, signal: Option<&AbortSignal>) -> Result<Video, String> {
    #[cfg(feature = "mock")]
    {
        let _ = (id, signal);
        Err("示例站点不提供影片播放。".into())
    }
    #[cfg(not(feature = "mock"))]
    request(&format!("/{}", urlencoding::encode(id)), signal).await
}

pub(crate) async fn search(
    q: &str,
    mode: VideoSearchMode,
    limit: usize,
    signal: Option<&AbortSignal>,
) -> Result<Vec<VideoHit>, String> {
    #[cfg(feature = "mock")]
    {
        let _ = (q, mode, limit, signal);
        Ok(Vec::new())
    }
    #[cfg(not(feature = "mock"))]
    {
        if q.chars().count() > 128 {
            return Err("请输入不超过 128 个字符的搜索词。".to_owned());
        }
        let mode = match mode {
            VideoSearchMode::Hybrid => "hybrid",
            VideoSearchMode::Keyword => "keyword",
            VideoSearchMode::Semantic => "semantic",
        };
        request(&format!("/search?q={}&mode={mode}&limit={limit}", urlencoding::encode(q)), signal)
            .await
    }
}
