# Publishing and background workers

Apply the channel-specific rules to every publishing task. Read only the
skills needed for the work. Check [storage and operations](operations.md)
before writing data or validating an active service.

## Xiaohongshu Publishing & Copywriting (Hard Rule)
When generating Xiaohongshu (`小红书`) cards/copy or publishing notes via
Creator Center (`xiaohongshu-tech-note-publisher`), strictly prevent
off-platform traffic-diversion throttling (`站外引流限流`):
- **No link mentions or diversion wording in title or body**: Never write
  `个人博客`, `已导入博客`, `全文见博客`, `链接放评论区`, `评论区置顶`, `见评论区`,
  `点击主页`, `私信获取`, or any external URLs/domains in the title or body copy;
  close the post naturally as a self-contained technical note.
- **No domains or diversion text on slide images (OCR gate)**: Never render
  `ackingliu.top`, `staticflow.cc`, any `.top`/`.com`/`.cc`/`.gg` domain, QR
  codes, or phrases like `完整精翻入库` / `链接见评论区` anywhere on slides.
- **Comment-section link format (natural paragraph, no `https://`, no ad tone)**:
  When posting the full-article address in comments, never post a bare URL,
  never include `https://` or `http://`, and avoid promotional/salesy symbols or
  slogans (`🔗`, "速戳", "必看"); weave the protocol-free path
  (`ackingliu.top/posts/<slug>`) naturally inside a calm, conversational
  paragraph noting full translation and clean reading layout.

## Skill Routing (Soft Rule)
Use the following skill (`skills/<name>/SKILL.md`, symlinked under
`.agents/skills` and `.claude/skills`) by default according to task type:

- Publishing/syncing Markdown or images into LanceDB, or table/API verification:
  `staticflow-cli-publisher`
- Ingesting external blog posts (HTML or Markdown sources, with optional translation):
  `external-blog-repost-publisher`
- AI-powered comment review and response generation:
  `comment-review-ai-responder`
- Managing Hugging Face dataset Git/Xet repositories:
  `huggingface-git-xet-dataset-publisher`
- Translating one Chinese article into full English and rewriting bilingual summaries:
  `article-bilingual-translation-publisher`
- Regenerating or improving `detailed_summary.zh/en` only:
  `article-summary-architect`
- Writing, restructuring, or auditing source-verified original technical blog posts (default blog writing skill):
  `technical-blog-writer`
- Writing mechanism-first technical implementation documentation/specs:
  `tech-impl-deep-dive-writer`
- Writing or reviewing book-length source-verified deep-dive monographs in the author's voice:
  `deep-dive-blog-style`
- Ingesting music files (Netease search/download, NCM decrypt, local mp3/flac):
  `music-ingestion-publisher`
- Optimizing (compact + prune) LanceDB tables:
  `lancedb-optimize`
- Setting up Caddy HTTPS reverse proxy:
  `caddy-https-reverse-proxy`
- Upgrading the local backend behind Pingora with blue-green cutover:
  `selfhosted-gateway-seamless-upgrade`
- Ingesting JS-heavy external pages as standalone interactive mirrors:
  `interactive-page-repost-publisher`
- Operating the gpt2api-rs image gateway (lifecycle, admin, StaticFlow integration):
  `gpt2api-rs-admin`
- Multi-provider LLM admin console (create/edit keys, accounts, groups,
  fallback graphs, usage, host resources, moderation, runtime config):
  `deps/llm-access/apps/llm-access-frontend` and `deps/llm-access/AGENTS.md`.
  Not the Yew `/admin/kiro-gateway*` or `/admin/llm-gateway*` pages.
- Checking daily Kiro usage credits and account breakdowns:
  `kiro-usage-day-report`
- Recalibrating Kiro cache-estimation coefficients from usage samples:
  `kiro-kmodel-calibrator`
- Importing local Kiro CLI SQLite credentials or onboarding Kiro accounts:
  `kiro-local-account-importer`, `kiro-social-onboarder`,
  `kiro-github-google-onboarder`, `kiro-aws-builder-id-onboarder`,
  `aws-builder-id-kiro-account-workflow`, `aws-builder-id-security`,
  `kiro-outlook-prism-onboarder`
- Automating pickup-code ZIP retrieval from plus.keria.cc.cd:
  `keria-plus-pickup`
- Submitting or approving pending LLM Gateway account contributions in bulk:
  `submitting-llm-gateway-account-batches`,
  `approving-llm-gateway-account-batches`
- Rotating GitHub/Google account passwords or drafting GitHub suspension appeals:
  `github-password-rotator`, `google-password-rotator`,
  `github-account-suspension-appeal`
- Searching local Codex session history:
  `codex-session-history`
- Drafting GitHub PR titles, bodies, and maintainer comments:
  `github-pr-message-writer`
- Generating Xiaohongshu (小红书) 3:4 Swiss editorial cards/copy or publishing notes in Creator Center:
  `xiaohongshu-tech-note-publisher`

If multiple skills apply, use the smallest set that fully covers the task.

## Author Field Convention (Soft Rule)
When writing/updating article records:
- Preferred author values: `ackingliu` or `LB7666`
- If user explicitly specifies one, follow the user input
- If not specified:
  - default to `ackingliu` for engineering/deep-dive/system notes
  - use `LB7666` for content explicitly marked as personal/brand output

## Worker Architecture
Three background AI workers run as Codex agents, spawned by the backend via
`mpsc` channels and shell runner scripts:

| Worker | Runner Script | Skill | DB |
|---|---|---|---|
| Comment AI | `scripts/comment_ai_worker_runner.sh` | `comment-review-ai-responder` | comments DB |
| Music Wish | `scripts/music_wish_worker_runner.sh` | `music-ingestion-publisher` | music DB |
| Article Request | `scripts/article_request_worker_runner.sh` | `external-blog-repost-publisher` | content DB |

Key conventions:
- DB path propagation: `main.rs` → `AppState` → `WorkerConfig` → payload JSON field + env var
- Worker workdir: configurable via `*_WORKDIR` env var, defaults to backend process cwd
- Context discovery: prompt instructs agent to check for and read `AGENTS.md`,
  `CLAUDE.md`, `README.md`, `CONTRIBUTING.md` in workdir (agent-driven, not injected)
- Result files: written to `/tmp/staticflow-*-results/` as JSON
- All data processing in workers happens under `/tmp/`, not the project root
