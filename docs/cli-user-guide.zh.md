# StaticFlow CLI 使用手册（LanceDB）

> 本文档面向 `sf-cli` 二进制使用方式，覆盖：
> - 内容主表与资源表（`articles` / `images` / `taxonomies`）
> - backend 运行时与请求表（`article_views` / `api_behavior_events` / `article_requests*`）
> - 交互镜像表（`interactive_pages` / `interactive_page_locales` / `interactive_assets`）
> - 本地遗留 LLM gateway 迁移源表（`llm_gateway_keys` / `llm_gateway_usage_events` / `llm_gateway_runtime_config`；生产已迁至独立 `llm-access`）
> - backend 评论体系表（`comment_tasks` / `comment_published` / `comment_audit_logs` / `comment_ai_runs*`，位于评论专用 DB）
> - 音乐库表（`songs` / `music_plays` / `music_comments` / `music_wishes*`，位于音乐专用 DB）
> - 全量 CRUD（增删改查）命令
> - 每个字段的语义与来源
> - 索引、检索、调试方式

---

## 1. 快速开始

### 1.1 编译二进制

```bash
# 从仓库根目录执行。macOS 上确认版本含 huacnlee/cargo。
cargo -V
df -h . "${CARGO_HOME:-$HOME/.cargo}"
scripts/build_host.sh cli --release
export PATH="$PWD/target/release-backend:$PATH"
sf-cli --help
```

开发时去掉 `--release`，运行 `./target/debug/sf-cli`。切换到后端时使用
`scripts/build_host.sh backend`，保持相同的编译模式，或用 `both` 一次构建两者。
详见[共享编译产物](development.md#shared-host-builds)。

写入前确认 CLI 与后端来自同一版本。升级存储后停用旧的二进制快照。

### 1.2 初始化数据库

```bash
sf-cli init --db-path ./data/lancedb
```

会自动创建并初始化内容导入直接依赖的基础表：
- `articles`
- `images`
- `taxonomies`

说明：
- `article_views`、`api_behavior_events`、`article_requests*`、`interactive_*`、`llm_gateway_*` 属于运行时/专项流程表，不依赖 `sf-cli init` 预创建。
- 这些表会在对应 backend/worker/interactive 流程首次写入时自动创建。

首次执行 `sf-cli video --db-path "$CONTENT_DB" import` 会按需建立 `videos`、`video_assets` 和 `video_segments`。使用已有的主内容库路径。影片 ID 对应一个确定剪辑版本，重复导入会校验内容，冲突则报错。完整准备步骤见[视频制作与入库](../video/README.md)。

```bash
sf-cli video --db-path "$CONTENT_DB" verify --id three-days-of-happiness
sf-cli video --db-path "$CONTENT_DB" search --query 青梅竹马 --mode hybrid
```

### 1.3 一键全量测试（推荐）

```bash
# 默认编译 debug 二进制并全量验证
./scripts/test_cli_e2e.sh

# 需要 release 验证时
BUILD_PROFILE=release ./scripts/test_cli_e2e.sh

# 指定已有 binary 与工作目录
CLI_BIN=sf-cli WORKDIR=./tmp/cli-e2e ./scripts/test_cli_e2e.sh
```

脚本会自动：
- 读取 `docs/*.md` 内容生成分类、标签、摘要
- 写入 `articles` / `taxonomies`
- 导入 `content/images/*` 到 `images`
- 生成临时 notes 再执行 `sync-notes`（验证图片重写）
- 覆盖 `query`、`db`、`api` 全量能力并做断言校验

---

## 2. 数据模型总览（无硬编码词典）

当前数据模型跨三个 LanceDB 根目录（Content DB / Comments DB / Music DB）：

主内容库（Content DB，`LANCEDB_URI`，默认 `.../lancedb`）：
- `articles`：文章主体、元数据、文本向量、双语字段、转载/交互关联字段
- `images`：原图 blob v2、缩略图二进制、图像向量
- `taxonomies`：分类/标签元数据（含 `description`）
- `article_views`：浏览事件与趋势分桶（按天/小时，`Asia/Shanghai`）
- `api_behavior_events`：API 行为监控与请求性能事件

内容请求库（同一 Content DB，独立 worker 使用）：
- `article_requests`：用户提交的文章请求
- `article_request_ai_runs`：文章请求 worker 执行批次
- `article_request_ai_run_chunks`：worker 输出分片

交互镜像库（同一 Content DB，独立 HTML 入口）：
- `interactive_pages`：交互页元数据与入口配置
- `interactive_page_locales`：交互页多语言版本元数据
- `interactive_assets`：交互页 HTML/CSS/JS/图片/字体等资源；资源字节采用 blob v2

本地遗留 LLM gateway 表（同一 Content DB，历史迁移源，当前生产控制面已迁往云端 Neon + 独立 `llm-access` 服务）：
- `llm_gateway_keys`：历史公开/私有 API key、状态、额度与累计计费
- `llm_gateway_usage_events`：历史按请求落库的使用账本与诊断字段
- `llm_gateway_runtime_config`：历史运行时配置

评论库（Comments DB，`COMMENTS_LANCEDB_URI`，默认 `.../lancedb-comments`）：
- `comment_tasks`：评论任务队列（待审核、处理中、失败等状态）
- `comment_published`：审核通过且 AI 回复完成的公开评论
- `comment_audit_logs`：评论审核动作审计日志
- `comment_ai_runs`：每次 AI 执行批次元数据（状态、退出码、最终回复）
- `comment_ai_run_chunks`：AI 输出分片（stdout/stderr），支持后台拼接完整输出

音乐库（Music DB，`MUSIC_LANCEDB_URI`，默认 `.../lancedb-music`）：
- `songs`：音频本体（`audio_data` 采用 blob v2）、封面、歌词、检索文本与向量
- `music_plays`：播放记录统计
- `music_comments`：歌曲评论
- `music_wishes` / `music_wish_ai_runs` / `music_wish_ai_run_chunks`：点歌许愿单与后台 Codex worker 执行日志

说明：
- 评论库由 backend 自动创建和维护；`sf-cli init` 只初始化主内容库表。
- 当前生产库的所有表都启用了 stable row ID。
- 当前 blob v2 表为：`images.data`、`interactive_assets.bytes`、`songs.audio_data`。

### 2.1 数据库表关系图（ER）

```mermaid
erDiagram
    ARTICLES {
      string id PK
      string title
      string content
      string summary
      list_tags tags
      string category
      string author
      string date
      string featured_image
      int read_time
      vector vector_en
      vector vector_zh
      timestamp created_at
      timestamp updated_at
    }

    IMAGES {
      string id PK
      string filename
      blob_v2 data
      binary thumbnail
      vector vector
      string metadata
      timestamp created_at
    }

    TAXONOMIES {
      string id PK
      string kind
      string key
      string name
      string description
      timestamp created_at
      timestamp updated_at
    }

    ARTICLE_VIEWS {
      string id PK
      string article_id
      timestamp viewed_at
      string day_bucket
      string hour_bucket
      string client_fingerprint
      timestamp created_at
      timestamp updated_at
    }

    COMMENT_TASKS {
      string task_id PK
      string article_id
      string entry_type
      string status
      string comment_text
      string selected_text
      string anchor_block_id
      string client_ip
      string ip_region
      string fingerprint
      int attempt_count
      timestamp created_at
      timestamp updated_at
    }

    COMMENT_PUBLISHED {
      string comment_id PK
      string task_id
      string article_id
      string author_name
      string author_avatar_seed
      string comment_text
      string ai_reply_markdown
      string ip_region
      timestamp published_at
    }

    COMMENT_AUDIT_LOGS {
      string log_id PK
      string task_id
      string action
      string operator
      string before_json
      string after_json
      timestamp created_at
    }

    COMMENT_AI_RUNS {
      string run_id PK
      string task_id
      string status
      string runner_program
      string runner_args_json
      string skill_path
      int exit_code
      string final_reply_markdown
      string failure_reason
      timestamp started_at
      timestamp completed_at
    }

    COMMENT_AI_RUN_CHUNKS {
      string chunk_id PK
      string run_id
      string task_id
      string stream
      int batch_index
      string content
      timestamp created_at
    }

    ARTICLES }o--|| TAXONOMIES : "category -> kind=category,key=normalize(category)"
    ARTICLES }o--o{ TAXONOMIES : "tags[] -> kind=tag,key=normalize(tag)"
    ARTICLES }o--o{ IMAGES : "featured_image=images/<image_id> (soft ref)"
    ARTICLES ||--o{ ARTICLE_VIEWS : "id -> article_id (view events)"
    ARTICLES ||--o{ COMMENT_TASKS : "id -> article_id (comment tasks)"
    ARTICLES ||--o{ COMMENT_PUBLISHED : "id -> article_id (published comments)"
    COMMENT_TASKS ||--o| COMMENT_PUBLISHED : "task_id -> task_id"
    COMMENT_TASKS ||--o{ COMMENT_AUDIT_LOGS : "task_id -> task_id"
    COMMENT_TASKS ||--o{ COMMENT_AI_RUNS : "task_id -> task_id"
    COMMENT_AI_RUNS ||--o{ COMMENT_AI_RUN_CHUNKS : "run_id -> run_id"
```

ER 备注：
- `article_views` 是持久化统计表；`id` 的去重分桶粒度来自运行时配置 `dedupe_window_seconds`（默认 60 秒），该配置由本地 admin 接口 `/admin/view-analytics-config` 维护，不是单独的数据表。
- 评论相关五张表默认位于 `COMMENTS_LANCEDB_URI`（与主内容库分离）。
- `comment_tasks.status` 典型流转：`pending -> approved -> running -> done`；也支持 `pending/failed -> running` 直接派发；失败可到 `failed`；拒绝会标记 `rejected` 且保留 task。

### 2.2 写入链路图

```mermaid
flowchart LR
    A[write-article] --> AR[(articles)]
    A --> TX[(taxonomies)]

    B[sync-notes] --> AR
    B --> IM[(images)]
    B --> TX

    C[write-images] --> IM

    D[db upsert-article] --> AR
    E[db upsert-image] --> IM

    F["backend /api/articles/:id/view"] --> AV[(article_views)]

    G["backend /api/comments/submit"] --> CT[(comment_tasks)]
    H["backend /admin/comments/tasks/:id/approve-and-run"] --> CW[comment worker]
    H --> CAR[(comment_ai_runs)]
    CW --> CP[(comment_published)]
    CW --> CAC[(comment_ai_run_chunks)]
    H --> AL[(comment_audit_logs)]
    I["backend /admin/comments/tasks/:id/ai-output"] --> CAR
    I --> CAC
```

---

## 3. 字段字典（逐字段说明）

## 3.1 `articles` 字段

| 字段 | 类型 | 必填 | 说明 | 写入来源 |
|---|---|---:|---|---|
| `id` | `Utf8` | 是 | 文章主键 | `write-article --id` 或文件名/相对路径推导 |
| `title` | `Utf8` | 是 | 标题 | frontmatter `title` / 首个 heading / 文件名 |
| `content` | `Utf8` | 是 | Markdown 正文 | Markdown body |
| `content_en` | `Utf8?` | 否 | 英文正文 | frontmatter / `--content-en-file` / bilingual 更新 |
| `summary` | `Utf8` | 是 | 摘要 | CLI 参数/frontmatter/自动摘要（sync） |
| `detailed_summary` | `Utf8?` | 否 | 双语详细摘要 JSON | `--summary-zh-file` + `--summary-en-file` / bilingual 更新 |
| `tags` | `List<Utf8>` | 是 | 标签数组 | CLI 参数或 frontmatter |
| `category` | `Utf8` | 是 | 分类名 | CLI 参数或 frontmatter |
| `author` | `Utf8` | 是 | 作者 | frontmatter 或默认值 |
| `date` | `Utf8` | 是 | 日期字符串（YYYY-MM-DD） | `--date` > frontmatter > 当前日期 |
| `featured_image` | `Utf8?` | 否 | 封面图引用 | 常见形态：`images/<image_id>` |
| `read_time` | `Int32` | 是 | 预计阅读分钟 | frontmatter 或自动估算 |
| `article_kind` | `Utf8?` | 否 | 文章类型 | 普通文章 / 外部转载 / 交互转载 |
| `source_url` | `Utf8?` | 否 | 原始来源 URL | external/interactive 流程写入 |
| `interactive_page_id` | `Utf8?` | 否 | 交互镜像关联 ID | 关联 `interactive_pages.id` |
| `vector_en` | `FixedSizeList<Float32>?` | 否 | 英文语义向量 | 自动 embedding 或显式传入 |
| `vector_zh` | `FixedSizeList<Float32>?` | 否 | 中文语义向量 | 自动 embedding 或显式传入 |
| `created_at` | `Timestamp(ms)` | 是 | 创建时间戳 | 写入时生成 |
| `updated_at` | `Timestamp(ms)` | 是 | 更新时间戳 | 写入时生成 |

## 3.2 `images` 字段

| 字段 | 类型 | 必填 | 说明 |
|---|---|---:|---|
| `id` | `Utf8` | 是 | 图片主键（通常为内容 hash） |
| `filename` | `Utf8` | 是 | 原始文件名 |
| `data` | `Blob v2` | 是 | 原图二进制，物理布局由 Lance 管理 |
| `thumbnail` | `Binary?` | 否 | 缩略图二进制 |
| `vector` | `FixedSizeList<Float32>?` | 否 | 图像向量 |
| `metadata` | `Utf8` | 是 | JSON 字符串（宽高、来源、字节数等） |
| `created_at` | `Timestamp(ms)` | 是 | 创建时间戳 |

### 3.2.1 `thumbnail` 生成与读取细节

- 仅在 `write-images --generate-thumbnail` 或 `sync-notes --generate-thumbnail` 时生成缩略图；默认不生成。
- 尺寸由 `--thumbnail-size` 控制（默认 `256`），使用等比缩放到 `size x size` 边界框内。
- 缩略图统一编码为 **PNG 二进制**，存储在 `images.thumbnail`；原图存储在 blob v2 列 `images.data`。
- 取原图时先在固定快照上筛选元数据和 `_rowid`，再用同一快照的 `fetch_blob_files` 或 `fetch_blobs` 按逻辑行 ID 读取。缩略图查询只选普通列。
- 读取时（backend 与 `sf-cli api get-image` 一致）：`?thumb=true` 会优先返回 `thumbnail`，若 `thumbnail` 为空自动回退 `data` 原图。
- 当前实现中，HTTP `Content-Type` 按 `filename` 后缀推断；因此当原图是 `jpg` 且 `thumb=true` 时，响应头可能是 `image/jpeg`，但响应字节实际是 PNG（实现细节，调试时请留意）。

## 3.3 `taxonomies` 字段

| 字段 | 类型 | 必填 | 说明 |
|---|---|---:|---|
| `id` | `Utf8` | 是 | 复合主键：`kind:key` |
| `kind` | `Utf8` | 是 | 枚举语义：`category` / `tag` |
| `key` | `Utf8` | 是 | 规范化 key（slug 化） |
| `name` | `Utf8` | 是 | 展示名 |
| `description` | `Utf8?` | 否 | 说明文案；未提供时会兜底为 `name` |
| `created_at` | `Timestamp(ms)` | 是 | 创建时间戳 |
| `updated_at` | `Timestamp(ms)` | 是 | 更新时间戳 |

## 3.4 `article_views` 字段（backend 运行时）

| 字段 | 类型 | 必填 | 说明 |
|---|---|---:|---|
| `id` | `Utf8` | 是 | 去重键：`article_id:client_fingerprint:dedupe_bucket(dedupe_window_seconds)` |
| `article_id` | `Utf8` | 是 | 对应 `articles.id` |
| `viewed_at` | `Timestamp(ms)` | 是 | 浏览时间戳 |
| `day_bucket` | `Utf8` | 是 | 日期分桶（`YYYY-MM-DD`，`Asia/Shanghai`） |
| `hour_bucket` | `Utf8` | 是 | 小时分桶（`YYYY-MM-DD HH`，`Asia/Shanghai`） |
| `client_fingerprint` | `Utf8` | 是 | 客户端指纹（IP + UA 哈希） |
| `created_at` | `Timestamp(ms)` | 是 | 创建时间戳 |
| `updated_at` | `Timestamp(ms)` | 是 | 更新时间戳 |

说明：
- 该表由 backend 自动写入与维护，`sf-cli` 当前不提供专门的写入命令。
- 去重窗口命中时会更新同一行并返回 `counted=false`，不会增加累计浏览数（默认窗口 60 秒，可通过本地 admin 接口调整）。

## 3.5 `comment_tasks` 字段（评论库，backend 运行时）

| 字段 | 类型 | 必填 | 说明 |
|---|---|---:|---|
| `task_id` | `Utf8` | 是 | 评论任务主键 |
| `article_id` | `Utf8` | 是 | 对应 `articles.id` |
| `entry_type` | `Utf8` | 是 | `selection` 或 `footer` |
| `status` | `Utf8` | 是 | `pending/approved/running/done/failed/rejected` |
| `comment_text` | `Utf8` | 是 | 用户评论正文 |
| `selected_text` | `Utf8?` | 否 | 用户选中的正文片段 |
| `anchor_block_id` | `Utf8?` | 否 | 前端正文块锚点 ID（`data-sf-block-id`） |
| `anchor_context_before` | `Utf8?` | 否 | 选区前文摘要 |
| `anchor_context_after` | `Utf8?` | 否 | 选区后文摘要 |
| `client_ip` | `Utf8` | 是 | 客户端 IP（优先取 `x-forwarded-for`） |
| `ip_region` | `Utf8` | 是 | GeoIP 归属地 |
| `fingerprint` | `Utf8` | 是 | 去重指纹（IP + UA 等哈希） |
| `ua` / `language` / `platform` / `timezone` / `viewport` / `referrer` | `Utf8?` | 否 | 浏览器侧元信息 |
| `admin_note` | `Utf8?` | 否 | 审核备注 |
| `failure_reason` | `Utf8?` | 否 | worker 失败原因 |
| `attempt_count` | `Int32` | 是 | worker 尝试次数 |
| `created_at` / `updated_at` | `Timestamp(ms)` | 是 | 时间戳 |
| `approved_at` / `completed_at` | `Timestamp(ms)?` | 否 | 审核通过/完成时间 |

## 3.6 `comment_published` 字段（评论库，公开展示）

| 字段 | 类型 | 必填 | 说明 |
|---|---|---:|---|
| `comment_id` | `Utf8` | 是 | 已发布评论主键 |
| `task_id` | `Utf8` | 是 | 来源任务 ID |
| `article_id` | `Utf8` | 是 | 对应文章 ID |
| `author_name` | `Utf8` | 是 | 匿名作者名（如 `Reader-a1b2c3`） |
| `author_avatar_seed` | `Utf8` | 是 | 前端头像种子 |
| `author_hash` | `Utf8` | 是 | 匿名化作者哈希 |
| `comment_text` | `Utf8` | 是 | 用户评论正文 |
| `selected_text` / `anchor_block_id` / `anchor_context_before` / `anchor_context_after` | `Utf8?` | 否 | 选区评论定位上下文 |
| `ai_reply_markdown` | `Utf8` | 是 | AI 回复（Markdown） |
| `ip_region` | `Utf8` | 是 | IP 归属地 |
| `published_at` | `Timestamp(ms)` | 是 | 发布时间 |

## 3.7 `comment_audit_logs` 字段（评论库，审核审计）

| 字段 | 类型 | 必填 | 说明 |
|---|---|---:|---|
| `log_id` | `Utf8` | 是 | 审计日志主键 |
| `task_id` | `Utf8` | 是 | 对应任务 ID |
| `action` | `Utf8` | 是 | 动作（`created/patched/approved/approved_and_run/retried/rejected/task_deleted/published_patched/published_deleted` 等） |
| `operator` | `Utf8` | 是 | 操作人（如 `admin-ui` / `system`） |
| `before_json` | `Utf8?` | 否 | 变更前快照 |
| `after_json` | `Utf8?` | 否 | 变更后快照 |
| `created_at` | `Timestamp(ms)` | 是 | 记录时间 |

## 3.8 `comment_ai_runs` 字段（评论库，AI 执行批次）

| 字段 | 类型 | 必填 | 说明 |
|---|---|---:|---|
| `run_id` | `Utf8` | 是 | AI 执行批次主键 |
| `task_id` | `Utf8` | 是 | 对应评论任务 ID |
| `status` | `Utf8` | 是 | `running/success/failed` |
| `runner_program` | `Utf8` | 是 | 执行程序（如 `bash`） |
| `runner_args_json` | `Utf8` | 是 | runner 参数 JSON |
| `skill_path` | `Utf8` | 是 | 实际使用的 Skill 路径 |
| `exit_code` | `Int32?` | 否 | runner 退出码 |
| `final_reply_markdown` | `Utf8?` | 否 | 成功解析出的最终回复 |
| `failure_reason` | `Utf8?` | 否 | 执行/解析失败原因 |
| `started_at` / `updated_at` | `Timestamp(ms)` | 是 | 时间戳 |
| `completed_at` | `Timestamp(ms)?` | 否 | 批次结束时间 |

## 3.9 `comment_ai_run_chunks` 字段（评论库，AI 输出分片）

| 字段 | 类型 | 必填 | 说明 |
|---|---|---:|---|
| `chunk_id` | `Utf8` | 是 | 输出分片主键 |
| `run_id` | `Utf8` | 是 | 所属 AI 执行批次 |
| `task_id` | `Utf8` | 是 | 关联评论任务 ID |
| `stream` | `Utf8` | 是 | `stdout` / `stderr` |
| `batch_index` | `Int32` | 是 | 分片序号 |
| `content` | `Utf8` | 是 | 该分片的原始文本 |
| `created_at` | `Timestamp(ms)` | 是 | 入库时间 |

---

## 4. CRUD 命令总览（按能力分层）

CLI 有 3 组命令：
- **内容导入层**：`write-article` / `write-images` / `sync-notes`
- **表管理层**：`db ...`（接近数据库操作）
- **接口调试层**：`api ...`（与 backend API 一致）

---

## 5. C（Create / Upsert）

### 5.1 初始化和建表

```bash
sf-cli init --db-path ./data/lancedb
sf-cli db --db-path ./data/lancedb create-table taxonomies
```

### 5.2 写入单篇文章（推荐）

```bash
sf-cli write-article \
  --db-path ./data/lancedb \
  --file ./content/post-001.md \
  --date "2026-02-10" \
  --summary "文章摘要" \
  --tags "rust,wasm" \
  --category "Tech" \
  --category-description "Rust 与 WASM 工程实践" \
  --content-en-file ./tmp/content_en.md \
  --summary-zh-file ./tmp/detailed_summary_zh.md \
  --summary-en-file ./tmp/detailed_summary_en.md
```

同时会：
- upsert `articles`
- upsert `taxonomies`（`kind=category` 和 `kind=tag`）
- 默认自动执行 index-only optimize，保障新写入文章可立即被 FTS 检索覆盖
- 批量流水线可通过 `--no-auto-optimize` 关闭

日期优先级说明：
- 显式传入 `--date` 时，覆盖 frontmatter `date`
- 未传 `--date` 时使用 frontmatter `date`
- 两者都缺失时回退为当天日期

双语字段写入说明：
- `--content-en-file` 可显式写入 `articles.content_en`（覆盖 frontmatter `content_en`）
- `--summary-zh-file` + `--summary-en-file` 成对提供时写入 `articles.detailed_summary`（覆盖 frontmatter `detailed_summary`）

### 5.3 批量写入图片

```bash
sf-cli write-images \
  --db-path ./data/lancedb \
  --dir ./content/images \
  --recursive \
  --generate-thumbnail
```

默认自动执行 index-only optimize；批量流水线可加 `--no-auto-optimize`。

### 5.4 同步本地笔记目录

```bash
sf-cli sync-notes \
  --db-path ./data/lancedb \
  --dir ./content \
  --recursive \
  --generate-thumbnail
```

`sync-notes` 会自动：
- 处理 markdown 中本地图片并写入 `images`
- 重写图片链接为 `images/<sha256_id>`
- 写入 `articles`
- 写入 `taxonomies`
- 默认自动执行 index-only optimize（`articles` / `images`）
- 批量流水线可通过 `--no-auto-optimize` 关闭

### 5.5 直接 JSON upsert（底层调试）

```bash
sf-cli db --db-path ./data/lancedb upsert-article --json '{"id":"post-raw-1","title":"Raw","content":"# Raw","summary":"raw","tags":["raw"],"category":"Tech","author":"ops","date":"2026-02-10","featured_image":null,"read_time":1,"vector_en":null,"vector_zh":null,"created_at":1739160000000,"updated_at":1739160000000}'

sf-cli db --db-path ./data/lancedb upsert-image --json '{"id":"img-raw-1","filename":"raw.png","data":[],"thumbnail":null,"vector":[],"metadata":"{}","created_at":1739160000000}'
```

---

## 6. R（Read）

### 6.1 通用查询（表格/竖排）

```bash
sf-cli query --db-path ./data/lancedb --table articles --limit 10
sf-cli query --db-path ./data/lancedb --table articles --limit 1 --format vertical
```

### 6.2 数据库风格查询

```bash
sf-cli db --db-path ./data/lancedb list-tables
sf-cli db --db-path ./data/lancedb describe-table articles
sf-cli db --db-path ./data/lancedb count-rows articles --where "category='Tech'"
sf-cli db --db-path ./data/lancedb query-rows taxonomies --where "kind='category'" --columns key,name,description --format vertical
```

### 6.3 与 backend 同款 API 调试

```bash
sf-cli api --db-path ./data/lancedb list-articles --category Tech
sf-cli api --db-path ./data/lancedb get-article post-001
sf-cli api --db-path ./data/lancedb search --q "rust"
sf-cli api --db-path ./data/lancedb semantic-search --q "向量 检索"
sf-cli api --db-path ./data/lancedb related-articles post-001
sf-cli api --db-path ./data/lancedb list-tags
sf-cli api --db-path ./data/lancedb list-categories
sf-cli api --db-path ./data/lancedb list-images
sf-cli api --db-path ./data/lancedb search-images --id <image_id>
sf-cli api --db-path ./data/lancedb get-image <image_id_or_filename> --thumb --out ./tmp-thumb.bin
```

---

## 7. U（Update）

### 7.1 按条件更新

```bash
sf-cli db --db-path ./data/lancedb update-rows articles \
  --set "category='Architecture'" \
  --where "id='post-001'"

sf-cli db --db-path ./data/lancedb update-rows taxonomies \
  --set "description='架构与工程实践'" \
  --where "kind='category' AND key='tech'"
```

> 默认禁止无条件全表更新。若必须全表更新，显式加 `--all`。

通用 `update-rows` 可能重写整行，包括大对象。`write-music` 遇到已有歌曲 ID 时只更新元数据，保留原音频。`embed-songs` 和 `db reembed-image-vectors` 也只更新向量列，避免重写音频和原图。

### 7.2 通过 upsert 实现“有则更、无则插”

- `write-article`：按 `articles.id` merge upsert
- `sync-notes`：批量 upsert
- `db upsert-article` / `db upsert-image`：手动 JSON upsert

### 7.3 回填历史缺失向量（新增）

当历史数据存在以下情况时可使用：
- `content` 有值但 `vector_zh` 为空
- `content_en` 有值但 `vector_en` 为空

回填命令（先 dry-run）：

```bash
sf-cli db --db-path ./data/lancedb backfill-article-vectors --dry-run
```

正式执行（可选限流）：

```bash
sf-cli db --db-path ./data/lancedb backfill-article-vectors
sf-cli db --db-path ./data/lancedb backfill-article-vectors --limit 200
```

补充说明：
- 该命令只补空字段，不覆盖已有向量。
- 映射规则：`content -> vector_zh`，`content_en -> vector_en`。
- 执行后会自动尝试确保 `vector_en` / `vector_zh` 索引。

---

## 8. D（Delete）

### 8.1 删行

```bash
sf-cli db --db-path ./data/lancedb delete-rows articles --where "id='draft-001'"
sf-cli db --db-path ./data/lancedb delete-rows taxonomies --where "kind='tag' AND key='draft'"
```

> 默认禁止无条件全表删除；若必须全表，显式加 `--all`。

### 8.2 删索引 / 删表

```bash
sf-cli db --db-path ./data/lancedb list-indexes articles --with-stats
sf-cli db --db-path ./data/lancedb drop-index articles content_idx

sf-cli db --db-path ./data/lancedb drop-table taxonomies --yes
```

---

## 9. 索引与检索

### 9.1 索引策略

```bash
sf-cli ensure-indexes --db-path ./data/lancedb
sf-cli db --db-path ./data/lancedb ensure-indexes
```

顶层 `ensure-indexes` 处理文章和图片，也会检查同级音乐库中的歌曲表。可选音乐库缺失时跳过，已存在的表打不开或索引创建失败时命令报错。`db ensure-indexes` 只处理指定数据库里的受管表，可用 `--table` 限定某张表。`init` 和整库重写复用同一套索引策略。

当前策略：
- `articles.content`：FTS
- `articles.vector_en`、`articles.vector_zh`、`images.vector`、`songs.vector_en`、`songs.vector_zh` 有非空向量时默认新建 `IVF_FLAT` 索引。小型库在单分区内直接计算原始向量距离，避免 PQ 量化误差。分区数交给 Lance 按数据量确定。重写带有已有索引的表时保留原索引类型与向量距离度量。
- `songs.searchable_text`：FTS
- `taxonomies`：当前不建向量索引

关键说明：
- `ensure-indexes` 负责“建索引定义”。
- `optimize` 负责“把新写入行纳入索引覆盖”。
- `write-article` / `write-images` / `sync-notes` 默认会自动执行 index-only optimize。
- 若你显式使用了 `--no-auto-optimize`，请手动执行：

```bash
sf-cli db --db-path ./data/lancedb optimize articles
sf-cli db --db-path ./data/lancedb optimize images
```

若你希望立即回收未引用/孤儿文件（不等保留窗口），可以直接一键：

```bash
sf-cli db --db-path ./data/lancedb cleanup-orphans --table images
```

或对全部清理目标表统一执行（含 `article_views`，若该表不存在会自动跳过）：

```bash
sf-cli db --db-path ./data/lancedb cleanup-orphans
```

### 9.2 搜索路径

- 关键词检索：`api search`（优先 FTS，失败回退扫描）
- 语义检索：`api semantic-search`
  - 纯英文 query：优先 `vector_en`，若 0 召回自动回退 `vector_zh`
  - 非纯英文 query：按语言检测选择主向量列（中文通常走 `vector_zh`），0 召回时回退另一列
  - `hybrid=true` 时，向量检索复用同一套“主列 + 0 召回回退”逻辑，再与词法检索做融合
  - `highlight` 通过语义分块打分选择最相关片段
- 相关文章：`api related-articles`
- 以图搜图：`api search-images`

---

## 10. frontmatter 建议（配合 write/sync）

推荐在 Markdown 中携带：

```yaml
---
title: "StaticFlow CLI 指南"
summary: "..."
tags: ["rust", "lancedb"]
category: "Tech"
category_description: "Rust + LanceDB 工程实践"
author: "boliu"
date: "2026-02-10"
featured_image: "./images/demo.png"
read_time: 6
---
```

---

## 11. 常见排障

### 11.1 列名写错

使用 `db query-rows` / `db update-rows` 时，如果字段不存在，CLI 会返回：
- 当前表 schema 字段列表
- 可能的字段名建议（Did you mean）

### 11.2 表名写错

CLI 会返回：
- 可用表列表
- 可能的表名建议

### 11.3 为什么 `taxonomies.description` 为空？

该字段来自 `taxonomies(kind='category')`。
请确认：
- 文章写入时有 `--category-description` 或 frontmatter `category_description`
- 或者通过 `db update-rows taxonomies ...` 手工补齐

---

## 12. 一条建议（实践）

在生产流程中建议固定这条链路：
1. `sync-notes` 持续导入（默认自动 optimize）
2. 批量场景如关闭了 auto optimize，则在批次末尾执行 `ensure-indexes` + `db optimize ...`
3. 需要立刻回收空间时，执行 `db cleanup-orphans [--table <table>]`
4. 用 `api` 子命令做线上问题复现（无需起 backend）
5. 用 `db query-rows ... --format vertical` 精确排查单行数据

这样可以把”数据落库、检索效果、API 输出”统一在一条 CLI 调试链路里。

---

## 13. 表重建与整库迁移

### 13.1 选择操作

日常整理碎片使用 `db optimize <表名> --all`。升级文件格式、Blob 存储策略或稳定行 ID 时，先用 `db rewrite-storage` 把每个数据库写入独立目录。同一套新版后端、CLI 和维护程序都验证通过后再切换。旧版客户端无法安全维护托管的 Blob 文件。

新表使用 Lance 当前稳定文件格式、v2 清单路径和稳定行 ID。`images.data`、`interactive_assets.bytes` 和 `songs.audio_data` 使用托管 Blob v2，`images.thumbnail` 保留普通 `Binary`。Lance 按大小决定内联、打包或独立存储。压实时可复用托管对象。重建会重新分配内部行 ID，跨库引用必须使用业务主键。

**旧版 StaticFlow fork 的特殊清单**

若出现 `DataFragment.overlays` 解码错误，先检查写入版本。早期 fork（Lance `201c6687`）使用 Protobuf 字段 11 保存 `blob_source_keys`，新版把该编号分配给 `overlays`。两者不能混读。保留源库和不可变快照，用原始版本读取受影响的表。在独立目录原样导出全部普通列，把载荷读为 `LargeBinary`，不要复制描述符。通过同一快照的物理地址导出，再按逻辑行 ID 独立回读，逐条检查业务键、空值、长度和所有内容。记录旧索引清单。将已验证的中间表与其他快照表组合为迁移输入，执行下节的重写并复核索引。不能通过删除清单字段或改文件名来转换这类数据。

### 13.2 生成独立数据库

先检查空闲空间，预留整套新库及索引构建所需的临时空间。遵守仓库的单构建限制。示例使用同一文件系统下的独立目录。

```bash
set -eu
umask 077
if [ "$(uname -s)" = Darwin ]; then
  root="$HOME/static-flow-data"
else
  root=/mnt/wsl/data4tb/static-flow-data
fi
df -h "$root" . "${CARGO_HOME:-$HOME/.cargo}"
scripts/build_host.sh cli --release
cli="$PWD/target/release-backend/sf-cli"
mkdir -p "$root/generations"
next=$(mktemp -d "$root/generations/lance.XXXXXX")
for db in lancedb lancedb-comments lancedb-music; do
  "$cli" db --db-path "$root/$db" audit-storage
  "$cli" db --db-path "$root/$db" rewrite-storage --destination "$next/$db"
  "$cli" db --db-path "$root/$db" rewrite-storage --destination "$next/$db" --verify-only
  "$cli" db --db-path "$next/$db" audit-storage
done
"$cli" db --db-path "$next/lancedb-music" verify-audio
```

`rewrite-storage` 保留最新快照的全部有效行、额外业务列和表元数据。它重建索引，核对索引名称、类型、向量距离度量和未索引行数，逐列比对源表和目标表。源库通过同一快照的 Blob 描述符读取原始内容，目标库通过逻辑 `_rowid` 回读。校验包括空值、零字节值、向量、缩略图、完整音频和业务主键。检查失败时禁止切换。源表带有标签、分支或不支持的索引时，先处理这些依赖。

`verify-audio` 只读检查 `songs` 的一个固定快照，每批最多回读 4 首歌曲。指定 `--ids 'id1,id2'` 可检查特定歌曲，任一 ID 缺失都会报错。命令不会初始化音乐库。要确认音频与源库逐字节相同，还需执行上面的 `rewrite-storage --verify-only`。

默认按顺序处理所有表。指定 `--table images` 可单独生成或验证某张表。命令拒绝覆盖已有目标表。扫描批次默认上限为 4096 行，音频表进一步限制为 4 行，其余 Blob 表限制为 32 行。一个扫描批次不会单独提交一个版本。

### 13.3 在线写入和切换

1. 优先在只读快照上执行重写。准备切换时，暂停源端写入并等待已接收的写入完成。核对原表版本与当前版本，发生变化的表需要重新生成或同步。多张表之间没有统一事务。
2. 若只有 `api_behavior_events` 发生了追加，在旧写入器已排空、新写入器尚未落盘时运行下列命令。它先检查新库每一行与源表前缀完全一致，再追加剩余行和更新索引。旧记录被修订、删除或重排时应重新生成这张表。

```bash
"$cli" db --db-path "$root/lancedb" catch-up-behavior-events --destination "$next/lancedb"
"$cli" db --db-path "$root/lancedb" rewrite-storage --destination "$next/lancedb" --verify-only
```

3. 数据库根目录内的 Git 仓库、README 和其他非表文件需独立保留。表重写不包含 Lance 历史版本。相邻的 `lancedb.world.sqlite3` 单独管理，切换 Lance 目录时保持其原路径。
4. 在隔离端口验证后端健康、文章和搜索、评论、原图、缩略图、交互资源、音乐和 HTTP Range。使用蓝绿切换时保持 Pingora 进程运行。将三个稳定入口指向同一代新目录，确保 CLI、后台任务和后端使用相同入口。
5. 重复核对本地和公网接口及增量写入，确认没有进程仍在用旧目录。仅在已获授权且全部校验通过后清理已替换的旧表。若新库已收到独立写入，回滚前必须先核对并迁移这些写入。

### 13.4 单表维护命令

需要原地维护时先停止该表的写入。以下命令会在换表前校验新表，原表保存在命令输出的备份路径。

```bash
"$cli" db --db-path "$root/lancedb" rebuild-table-stable images
"$cli" db --db-path "$root/lancedb" migrate-images-blob-v2
"$cli" rebuild-songs-table --db-path "$root/lancedb-music" --batch-size 4
```

前两条对已满足当前格式要求的表默认跳过，最后一条强制重建歌曲表。仅补充可空列时可使用 LanceDB 的 `add_columns().transform(NewColumnTransform::AllNulls(...)).execute()`。
