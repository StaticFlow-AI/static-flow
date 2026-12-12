# StaticFlow documentation

## Use

- [Getting started](usage.md) covers serving the site, importing notes and using HTTP endpoints.
- [CLI 使用手册](cli-user-guide.zh.md) covers queries, embeddings, media, indexing and [safe migration](cli-user-guide.zh.md#13-表重建与整库迁移).
- [Frontend commands](../crates/frontend/README.md) cover development and the 3D blog.

## Design and operations

- [Architecture](architecture.md) maps workspace members, public build dependencies and the console boundary.
- [Frontend architecture](frontend-architecture.md) describes the Yew site.
- [Storage and operations](operations.md) covers live data roots, service ownership and runtime logs.
- [Operations runbook](ops-runbook.md) and [host monitoring](llm-access-monitor.md) cover production recovery.
- [Publishing and workers](agent-workflows.md) covers skill selection, author fields and worker conventions.

## Project

- [Repository guidelines](../AGENTS.md) · [Rust standard](RUST.md)
- [Development, CI and Git](development.md) covers build limits, verification and child-first publication.
