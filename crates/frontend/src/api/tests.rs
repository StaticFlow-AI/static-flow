use super::*;

















#[test]
fn derive_local_media_api_base_from_http_api_base_uses_backend_origin() {
    let base = derive_local_media_api_base_from_api_base("http://127.0.0.1:39080/api");
    assert_eq!(base, "http://127.0.0.1:39080/admin/local-media/api");
}




#[test]
fn derive_local_media_api_base_from_same_origin_falls_back_to_relative_admin_path() {
    let base = derive_local_media_api_base_from_api_base("");
    assert_eq!(base, "/admin/local-media/api");
}

#[test]
fn resolve_local_media_asset_url_for_base_rewrites_relative_admin_asset_to_backend_origin() {
    let url = resolve_local_media_asset_url_for_base(
        "http://127.0.0.1:39080/admin/local-media/api",
        "/admin/local-media/api/poster?file=demo.mp4",
    );
    assert_eq!(url, "http://127.0.0.1:39080/admin/local-media/api/poster?file=demo.mp4");
}

#[test]
fn resolve_local_media_asset_url_for_base_keeps_same_origin_relative_path_when_base_is_relative() {
    let url = resolve_local_media_asset_url_for_base(
        "/admin/local-media/api",
        "/admin/local-media/api/playback/raw?file=demo.mp4",
    );
    assert_eq!(url, "/admin/local-media/api/playback/raw?file=demo.mp4");
}

#[test]
#[cfg(not(feature = "mock"))]
fn build_admin_local_media_raw_playback_uses_raw_mode_and_encoded_url() {
    let response = build_admin_local_media_raw_playback("未归类/demo clip.mp4");
    assert_eq!(response.status, LocalMediaPlaybackStatus::Ready);
    assert_eq!(response.mode, Some(LocalMediaPlaybackMode::Raw));
    assert_eq!(response.title, "demo clip.mp4");
    assert!(response
        .player_url
        .as_deref()
        .unwrap_or_default()
        .contains("playback/raw?file=%E6%9C%AA%E5%BD%92%E7%B1%BB%2Fdemo%20clip.mp4"));
}

#[test]
fn build_admin_local_media_upload_tasks_url_uses_admin_prefix() {
    assert!(build_admin_local_media_upload_tasks_url()
        .ends_with("/admin/local-media/api/uploads/tasks"));
}

#[test]
fn compaction_runtime_config_deserializes_worker_count() {
    let config: CompactionRuntimeConfig = serde_json::from_str(
        r#"{
                "enabled": true,
                "scan_interval_seconds": 900,
                "fragment_threshold": 128,
                "prune_older_than_hours": 1,
                "worker_count": 4
            }"#,
    )
    .expect("compaction config should parse");

    assert_eq!(config.worker_count, 4);
}

#[test]
fn music_runtime_config_deserializes_admin_payload() {
    let config: MusicRuntimeConfig = serde_json::from_str(
        r#"{
                "play_dedupe_window_seconds": 60,
                "comment_rate_limit_seconds": 90,
                "list_default_limit": 20
            }"#,
    )
    .expect("music config should parse");

    assert_eq!(config.play_dedupe_window_seconds, 60);
    assert_eq!(config.comment_rate_limit_seconds, 90);
    assert_eq!(config.list_default_limit, 20);
}
