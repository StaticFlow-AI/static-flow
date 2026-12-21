use yew::prelude::*;
use yew_router::prelude::*;

use crate::{
    components::{footer::Footer, header::Header},
    music_context::{MusicAction, MusicPlayerContext},
    pages,
};


#[derive(Routable, Clone, PartialEq, Debug)]
pub enum Route {
    #[cfg(not(feature = "mock"))]
    #[at("/")]
    Home,
    #[cfg(feature = "mock")]
    #[at("/static_flow/")]
    Home,

    #[cfg(not(feature = "mock"))]
    #[at("/latest")]
    LatestArticles,
    #[cfg(feature = "mock")]
    #[at("/static_flow/latest")]
    LatestArticles,

    #[cfg(not(feature = "mock"))]
    #[at("/studio")]
    Studio,
    #[cfg(feature = "mock")]
    #[at("/static_flow/studio")]
    Studio,

    #[cfg(not(feature = "mock"))]
    #[at("/posts")]
    Posts,
    #[cfg(feature = "mock")]
    #[at("/static_flow/posts")]
    Posts,

    #[cfg(not(feature = "mock"))]
    #[at("/posts/:id")]
    ArticleDetail { id: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/posts/:id")]
    ArticleDetail { id: String },

    #[cfg(not(feature = "mock"))]
    #[at("/posts/:id/interactive")]
    ArticleInteractive { id: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/posts/:id/interactive")]
    ArticleInteractive { id: String },

    #[cfg(not(feature = "mock"))]
    #[at("/posts/:id/raw/:lang")]
    ArticleRaw { id: String, lang: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/posts/:id/raw/:lang")]
    ArticleRaw { id: String, lang: String },

    #[cfg(not(feature = "mock"))]
    #[at("/tags")]
    Tags,
    #[cfg(feature = "mock")]
    #[at("/static_flow/tags")]
    Tags,

    #[cfg(not(feature = "mock"))]
    #[at("/tags/:tag")]
    TagDetail { tag: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/tags/:tag")]
    TagDetail { tag: String },

    #[cfg(not(feature = "mock"))]
    #[at("/categories")]
    Categories,
    #[cfg(feature = "mock")]
    #[at("/static_flow/categories")]
    Categories,

    #[cfg(not(feature = "mock"))]
    #[at("/categories/:category")]
    CategoryDetail { category: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/categories/:category")]
    CategoryDetail { category: String },

    #[cfg(not(feature = "mock"))]
    #[at("/search")]
    Search,
    #[cfg(feature = "mock")]
    #[at("/static_flow/search")]
    Search,

    #[cfg(not(feature = "mock"))]
    #[at("/llm-access/help")]
    LlmAccessGuide,
    #[cfg(feature = "mock")]
    #[at("/static_flow/llm-access/help")]
    LlmAccessGuide,

    #[cfg(not(feature = "mock"))]
    #[at("/llm-access")]
    LlmAccess,
    #[cfg(feature = "mock")]
    #[at("/static_flow/llm-access")]
    LlmAccess,

    #[cfg(not(feature = "mock"))]
    #[at("/llm-access/usage")]
    LlmAccessUsage,
    #[cfg(feature = "mock")]
    #[at("/static_flow/llm-access/usage")]
    LlmAccessUsage,

    #[cfg(not(feature = "mock"))]
    #[at("/llm-access/quota-status")]
    LlmAccessQuotaStatus,
    #[cfg(feature = "mock")]
    #[at("/static_flow/llm-access/quota-status")]
    LlmAccessQuotaStatus,

    #[cfg(not(feature = "mock"))]
    #[at("/kiro-access")]
    KiroAccess,
    #[cfg(feature = "mock")]
    #[at("/static_flow/kiro-access")]
    KiroAccess,

    #[cfg(not(feature = "mock"))]
    #[at("/admin")]
    Admin,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin")]
    Admin,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/llm-gateway")]
    AdminLlmGateway,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/llm-gateway")]
    AdminLlmGateway,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/llm-gateway/monitor")]
    AdminLlmGatewayMonitor,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/llm-gateway/monitor")]
    AdminLlmGatewayMonitor,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/llm-gateway/moderation")]
    AdminLlmGatewayModeration,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/llm-gateway/moderation")]
    AdminLlmGatewayModeration,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/llm-gateway/keys")]
    AdminLlmGatewayKeys,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/llm-gateway/keys")]
    AdminLlmGatewayKeys,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/llm-gateway/groups")]
    AdminLlmGatewayGroups,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/llm-gateway/groups")]
    AdminLlmGatewayGroups,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/llm-gateway/accounts")]
    AdminLlmGatewayAccounts,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/llm-gateway/accounts")]
    AdminLlmGatewayAccounts,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/llm-gateway/usage")]
    AdminLlmGatewayUsage,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/llm-gateway/usage")]
    AdminLlmGatewayUsage,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/llm-gateway/journal")]
    AdminLlmGatewayJournal,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/llm-gateway/journal")]
    AdminLlmGatewayJournal,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/llm-gateway/requests")]
    AdminLlmGatewayRequests,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/llm-gateway/requests")]
    AdminLlmGatewayRequests,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/llm-gateway/settings")]
    AdminLlmGatewaySettings,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/llm-gateway/settings")]
    AdminLlmGatewaySettings,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/kiro-gateway")]
    AdminKiroGateway,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/kiro-gateway")]
    AdminKiroGateway,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/kiro-gateway/upstream-channels")]
    AdminKiroAnthropicUpstreams,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/kiro-gateway/upstream-channels")]
    AdminKiroAnthropicUpstreams,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/kiro-gateway/accounts")]
    AdminKiroAccountStatus,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/kiro-gateway/accounts")]
    AdminKiroAccountStatus,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/kiro-gateway/accounts/manage")]
    AdminKiroGatewayAccountsManage,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/kiro-gateway/accounts/manage")]
    AdminKiroGatewayAccountsManage,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/kiro-gateway/keys")]
    AdminKiroGatewayKeys,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/kiro-gateway/keys")]
    AdminKiroGatewayKeys,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/kiro-gateway/models")]
    AdminKiroGatewayModels,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/kiro-gateway/models")]
    AdminKiroGatewayModels,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/kiro-gateway/groups")]
    AdminKiroGatewayGroups,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/kiro-gateway/groups")]
    AdminKiroGatewayGroups,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/kiro-gateway/usage")]
    AdminKiroGatewayUsage,
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/kiro-gateway/usage")]
    AdminKiroGatewayUsage,

    #[cfg(not(feature = "mock"))]
    #[at("/admin/comments/runs/:task_id")]
    AdminCommentRuns { task_id: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/comments/runs/:task_id")]
    AdminCommentRuns { task_id: String },

    #[cfg(not(feature = "mock"))]
    #[at("/admin/music-wishes/runs/:wish_id")]
    AdminMusicWishRuns { wish_id: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/music-wishes/runs/:wish_id")]
    AdminMusicWishRuns { wish_id: String },

    #[cfg(not(feature = "mock"))]
    #[at("/admin/article-requests/runs/:request_id")]
    AdminArticleRequestRuns { request_id: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/admin/article-requests/runs/:request_id")]
    AdminArticleRequestRuns { request_id: String },

    #[cfg(all(feature = "local-media", not(feature = "mock")))]
    #[at("/admin/local-media")]
    AdminLocalMedia,
    #[cfg(all(feature = "local-media", feature = "mock"))]
    #[at("/static_flow/admin/local-media")]
    AdminLocalMedia,

    #[cfg(all(feature = "local-media", not(feature = "mock")))]
    #[at("/admin/local-media/player")]
    AdminLocalMediaPlayer,
    #[cfg(all(feature = "local-media", feature = "mock"))]
    #[at("/static_flow/admin/local-media/player")]
    AdminLocalMediaPlayer,

    #[cfg(not(feature = "mock"))]
    #[at("/media/video")]
    MediaVideo,
    #[cfg(feature = "mock")]
    #[at("/static_flow/media/video")]
    MediaVideo,

    #[cfg(not(feature = "mock"))]
    #[at("/media/video/:id/production")]
    VideoJournal { id: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/media/video/:id/production")]
    VideoJournal { id: String },

    #[cfg(not(feature = "mock"))]
    #[at("/media/video/:id")]
    VideoPlayer { id: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/media/video/:id")]
    VideoPlayer { id: String },

    #[cfg(not(feature = "mock"))]
    #[at("/media/audio")]
    MediaAudio,
    #[cfg(feature = "mock")]
    #[at("/static_flow/media/audio")]
    MediaAudio,

    #[cfg(not(feature = "mock"))]
    #[at("/media/image")]
    MediaImage,
    #[cfg(feature = "mock")]
    #[at("/static_flow/media/image")]
    MediaImage,

    #[cfg(not(feature = "mock"))]
    #[at("/media/audio/:id")]
    MusicPlayer { id: String },
    #[cfg(feature = "mock")]
    #[at("/static_flow/media/audio/:id")]
    MusicPlayer { id: String },

    #[not_found]
    #[cfg(not(feature = "mock"))]
    #[at("/404")]
    NotFound,
    #[not_found]
    #[cfg(feature = "mock")]
    #[at("/static_flow/404")]
    NotFound,
}

/// Retain historical bookmarks while handing off to the maintained console.
fn gateway_console(destination: &'static str, workspace: &'static str) -> Html {
    html! {
        <pages::admin_llm_access_handoff::AdminLlmAccessHandoffPage
            destination={destination}
            workspace={workspace}
        />
    }
}

fn switch(route: Route) -> Html {
    match route {
        Route::Home => html! { <pages::home::HomePage /> },
        Route::LatestArticles => html! { <pages::latest_articles::LatestArticlesPage /> },
        Route::Studio => html! { <pages::studio::StudioPage /> },
        Route::Posts => html! { <pages::PostsPage /> },
        Route::ArticleDetail {
            id,
        } => {
            html! { <pages::article_detail::ArticleDetailPage id={id} /> }
        },
        Route::ArticleInteractive {
            id,
        } => {
            html! { <pages::interactive_article::InteractiveArticlePage id={id} /> }
        },
        Route::ArticleRaw {
            id,
            lang,
        } => {
            html! { <pages::article_raw::ArticleRawPage id={id} lang={lang} /> }
        },
        Route::Tags => html! { <pages::tags::TagsPage /> },
        Route::TagDetail {
            tag,
        } => {
            html! { <pages::tag_detail::TagDetailPage tag={tag} /> }
        },
        Route::Categories => html! { <pages::categories::CategoriesPage /> },
        Route::CategoryDetail {
            category,
        } => {
            html! { <pages::category_detail::CategoryDetailPage category={category} /> }
        },
        Route::Search => html! { <pages::search::SearchPage /> },
        Route::LlmAccessGuide => html! { <pages::llm_access_guide::LlmAccessGuidePage /> },
        Route::LlmAccess => html! { <pages::llm_access::LlmAccessPage /> },
        Route::LlmAccessUsage => html! { <pages::llm_access_usage::LlmAccessUsagePage /> },
        Route::LlmAccessQuotaStatus => {
            html! { <pages::kiro_access::KiroAccessPage /> }
        },
        Route::KiroAccess => html! { <pages::kiro_access::KiroAccessPage /> },
        Route::Admin => html! { <pages::admin::AdminPage /> },
        Route::AdminLlmGateway => gateway_console("/console","LLM Gateway"),
        Route::AdminLlmGatewayKeys => gateway_console("/console/kiro/keys","Kiro Keys"),
        Route::AdminLlmGatewayGroups => gateway_console("/console/kiro/groups","Kiro 账号组"),
        Route::AdminLlmGatewayAccounts => gateway_console("/console/kiro/accounts","Kiro 账号池"),
        Route::AdminLlmGatewayUsage => gateway_console("/console/usage/kiro","Kiro 用量"),
        Route::AdminLlmGatewayJournal => gateway_console("/console/journal","Usage Journal"),
        Route::AdminLlmGatewayRequests => gateway_console("/console/requests","LLM 申请审核"),
        Route::AdminLlmGatewaySettings => gateway_console("/console/system/runtime","llm-access 运行时配置"),
        Route::AdminLlmGatewayMonitor => gateway_console("/console/observability","LLM 运行监控"),
        Route::AdminLlmGatewayModeration => gateway_console("/console/policy/moderation","LLM 审核策略"),
        Route::AdminKiroGateway => gateway_console("/console/kiro/runtime","Kiro Gateway"),
        Route::AdminKiroGatewayAccountsManage => gateway_console("/console/kiro/accounts","Kiro 账号池"),
        Route::AdminKiroGatewayKeys => gateway_console("/console/kiro/keys","Kiro Keys"),
        Route::AdminKiroGatewayModels => gateway_console("/console/kiro/models","Kiro 模型目录"),
        Route::AdminKiroGatewayGroups => gateway_console("/console/kiro/groups","Kiro 账号组"),
        Route::AdminKiroGatewayUsage => gateway_console("/console/usage/kiro","Kiro 用量"),
        Route::AdminKiroAnthropicUpstreams => gateway_console("/console/kiro/upstreams","Anthropic 上游通道"),
        Route::AdminKiroAccountStatus => gateway_console("/console/kiro/health","Kiro 账号健康"),
        Route::AdminCommentRuns {
            task_id,
        } => {
            html! { <pages::admin_ai_stream::AdminCommentRunsPage task_id={task_id} /> }
        },
        Route::AdminMusicWishRuns {
            wish_id,
        } => {
            html! { <pages::admin_music_wish_stream::AdminMusicWishRunsPage wish_id={wish_id} /> }
        },
        Route::AdminArticleRequestRuns {
            request_id,
        } => {
            html! { <pages::admin_article_request_stream::AdminArticleRequestRunsPage request_id={request_id} /> }
        },
        #[cfg(feature = "local-media")]
        Route::AdminLocalMedia => html! { <pages::admin_local_media::AdminLocalMediaPage /> },
        #[cfg(feature = "local-media")]
        Route::AdminLocalMediaPlayer => {
            html! { <pages::admin_local_media_player::AdminLocalMediaPlayerPage /> }
        },
        Route::MediaVideo => html! { <pages::video::VideoLibrary /> },
        Route::VideoJournal {id} => html! { <pages::video::VideoJournal key={id.clone()} id={id.clone()} /> },
        Route::VideoPlayer {id} => html! { <pages::video::VideoPlayer key={id.clone()} id={id.clone()} /> },
        Route::MediaAudio => html! { <pages::music_library::MusicLibraryPage /> },
        Route::MediaImage => html! { <pages::image_library::ImageLibraryPage /> },
        Route::MusicPlayer {
            id,
        } => html! { <pages::music_player::MusicPlayerPage id={id} /> },
        Route::NotFound => html! { <pages::not_found::NotFoundPage /> },
    }
}

#[function_component(AppRouter)]
pub fn app_router() -> Html {
    html! {
        <BrowserRouter>
            <AppRouterInner />
        </BrowserRouter>
    }
}

#[function_component(AppRouterInner)]
fn app_router_inner() -> Html {
    let route = use_route::<Route>();

    // Auto-minimize player when navigating away from MusicPlayer page
    {
        let route = route.clone();
        let player_ctx = use_context::<MusicPlayerContext>();
        use_effect_with(route.clone(), move |route| {
            if let Some(ref ctx) = player_ctx {
                let is_player = matches!(route, Some(Route::MusicPlayer { .. }));
                if ctx.visible && !ctx.minimized && !is_player {
                    ctx.dispatch(MusicAction::Minimize);
                }
            }
            || ()
        });
    }

    {
        let route = route.clone();
        use_effect_with(route.clone(), move |active_route| {
            crate::seo::apply_route_seo(active_route.as_ref());
            || ()
        });
    }

    html! {
        <div class="flex flex-col bg-[var(--bg)]" style="min-height: 100vh; min-height: 100svh;">
            <Header />
            <div class="flex-1 min-w-0 pt-[var(--space-sm)]">
                <Switch<Route> render={switch} />
            </div>
            <Footer />
            <crate::components::persistent_audio::PersistentAudio />
            <crate::components::mini_player::MiniPlayer />
        </div>
    }
}
