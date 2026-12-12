# Running StaticFlow

Start with the [CLI quick start](../README.md#try-the-cli) in a fresh checkout.
Continue in the same shell. The test site uses `./data`. For an existing
installation, confirm all three data roots and read the [storage guide](operations.md)
first. Never aim a development server at a production directory.

## Serve the site

Install Trunk, Node.js 24, npm, curl, tar and Binaryen. The Rust toolchain file
includes the WASM target. Follow the [build budget](development.md#local-builds)
before each build. Check that no DB path overrides point to an existing installation.

```bash
cargo build --locked --release -p static-flow-backend -p sf-cli --jobs 4
export PATH="$CARGO_TARGET_DIR/release:$PATH"
bash scripts/build_frontend_selfhosted.sh
DB_ROOT="$PWD/data" bash scripts/start_backend_selfhosted.sh
```

Open [the local site](http://127.0.0.1:39080) or check
[backend health](http://127.0.0.1:39080/api/healthz). For hot reload, keep
the backend running and launch `bash scripts/start_frontend_with_api.sh --open`
in a second terminal with the same target directory. The development server
proxies `/api` to the backend. Stop Trunk before another Rust build.

## CLI

```bash
sf-cli sync-notes --db-path ./data/lancedb --dir ./content --recursive --generate-thumbnail
sf-cli query --db-path ./data/lancedb --table articles --limit 10
sf-cli db --db-path ./data/lancedb optimize articles
sf-cli api --db-path ./data/lancedb semantic-search --q "architecture"
```

See the [CLI guide](cli-user-guide.zh.md) for all commands and the
[database migration procedure](cli-user-guide.zh.md#13-表重建与整库迁移)
before switching an existing installation to managed Blob v2. Use the same
checkout for the backend, CLI and maintenance jobs.

## API Overview

| Endpoint | Description |
|----------|-------------|
| `GET /api/healthz` | Health check |
| `GET /api/articles` | Article list (tag/category filter) |
| `GET /api/articles/:id` | Article detail (`.../raw/:lang` for Markdown) |
| `GET /api/articles/:id/related` | Vector-similar articles |
| `GET /interactive-pages/:page_id` | Standalone mirrored interactive page |
| `GET /api/search?q=` | Full-text search |
| `GET /api/semantic-search?q=` | Cross-language vector search |
| `GET /api/images` | Image catalog (`/:id` for binary/thumbnail) |
| `GET /api/image-search?id=` | Image-to-image similarity search |
| `GET /api/image-search-text?q=` | Text-to-image vector search |
| `GET /api/music` | Music catalog, audio stream, and lyrics |
| `POST /api/comments/submit` | Submit article comment |
| `GET /api/comments/list` | Published comments for an article |
| `GET /api/tags` / `GET /api/categories` | Taxonomies |
