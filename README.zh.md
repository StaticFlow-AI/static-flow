<h1 align="center">StaticFlow</h1>
<p align="center">用 Markdown 写作，发布双语文章，检索自己的图片和音乐。</p>
<p align="center">
  <a href="https://github.com/StaticFlow-AI/static-flow/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/StaticFlow-AI/static-flow/actions/workflows/ci.yml/badge.svg"></a>
  · <a href="README.md">English</a> · <strong>中文</strong> · <a href="docs/README.md">文档</a>
</p>

StaticFlow 是一个本地优先的发布平台。Axum、Yew/WASM 和 LanceDB 在一台机器上提供文章、图片、音乐和交互页面。你可以按关键词、语义或图片搜索，后台任务负责评论审核、点歌和文章导入。

## 试用 CLI

准备好 Git、Rustup、Python 3.11+、本机编译工具和 `protoc`，在新仓库和空数据目录里运行以下命令。公开构建只需初始化脚本列出的依赖。
macOS 上请让 PATH 优先使用 [huacnlee/cargo](https://github.com/huacnlee/cargo)，由 Cargo 管理构建目录。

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

用 `scripts/build_host.sh backend` 构建后端，可[复用 CLI 已编译的存储库](docs/development.md#shared-host-builds)。

## 继续使用

- [启动网站、导入笔记和调用 API](docs/usage.md)
- [CLI 使用手册](docs/cli-user-guide.zh.md) · [旧库迁移与校验](docs/cli-user-guide.zh.md#13-表重建与整库迁移)
- [项目结构](docs/architecture.md) · [开发与 CI](docs/development.md) · [Rust 编码规范](docs/RUST.md)

## 许可证

MIT
