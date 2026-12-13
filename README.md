<h1 align="center">StaticFlow</h1>
<p align="center">Write in Markdown, publish in two languages and search your own media library.</p>
<p align="center">
  <a href="https://github.com/StaticFlow-AI/static-flow/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/StaticFlow-AI/static-flow/actions/workflows/ci.yml/badge.svg"></a>
  · <strong>English</strong> · <a href="README.zh.md">中文</a> · <a href="docs/README.md">Docs</a>
</p>

StaticFlow is a local-first publishing platform built with Axum, Yew/WASM
and LanceDB. One installation serves articles, images, music and interactive
pages. Search by keyword, meaning or image. Background workers handle comment
review, music requests and article imports.

## Try the CLI

Install Git, Rustup, Python 3.11+, a native compiler and `protoc`. Use a fresh checkout
and an empty data directory. Only public build dependencies are required.
On macOS, put [huacnlee/cargo](https://github.com/huacnlee/cargo) first on PATH.
Leave Cargo's build directories at their defaults.

```bash
git clone https://github.com/StaticFlow-AI/static-flow.git
cd static-flow
scripts/init_public_build_submodules.sh
cargo -V
df -h . "${CARGO_HOME:-$HOME/.cargo}"
scripts/build_host.sh cli
./target/debug/sf-cli init --db-path ./data/lancedb
./target/debug/sf-cli query --db-path ./data/lancedb --table articles --limit 10
```

Build the backend with `scripts/build_host.sh backend` to [reuse the same storage libraries](docs/development.md#shared-host-builds).

## Next steps

- [Start the site, import notes and query the API](docs/usage.md)
- [CLI reference](docs/cli-user-guide.zh.md) · [Migrate an existing database](docs/cli-user-guide.zh.md#13-表重建与整库迁移)
- [Architecture](docs/architecture.md) · [Development and CI](docs/development.md) · [Rust standard](docs/RUST.md)

## License

MIT
