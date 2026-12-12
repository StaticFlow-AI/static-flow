.PHONY: help install dev dev-backend dev-frontend build clean test check stop kill-backend kill-frontend fmt lint ci \
	bin bin-cli bin-backend bin-media bin-all host-libs dev-backend-build dev-backend-run

# Serialize Cargo recipes, including when invoked with make -j.
.NOTPARALLEL:

# Binary output directory
BIN_DIR ?= ./bin
ifndef CARGO_TARGET_DIR
export CARGO_TARGET_DIR := $(shell bash -c 'ROOT_DIR="$$PWD"; source scripts/lib_staticflow_paths.sh; printf "%s" "$$CARGO_TARGET_DIR"')
endif
CARGO_TARGET_ROOT ?= $(CARGO_TARGET_DIR)
export CARGO_BUILD_JOBS ?= 4
ifeq ($(shell uname -s),Darwin)
BUILD_GUARD := python3 -B scripts/guard_macos_build.py
endif
CARGO ?= $(BUILD_GUARD) rustup run $(shell scripts/ci_rust_toolchain_channel.sh) cargo
TARGET_DIR ?= $(CARGO_TARGET_ROOT)/release
BACKEND_TARGET_DIR ?= $(CARGO_TARGET_ROOT)/release-backend
export BACKEND_DEFAULT_FEATURES ?= 1
export BACKEND_FEATURES ?=
BACKEND_BIN_NAME ?= static-flow-backend
MEDIA_BIN_NAME ?= static-flow-media

# 默认目标：显示帮助信息
help:
	@echo "StaticFlow 开发工具"
	@echo ""
	@echo "使用方法："
	@echo "  make install           - 安装所有依赖"
	@echo "  make dev               - 一键启动前后端（推荐）"
	@echo "  make dev-backend       - 仅启动后端（端口3000）"
	@echo "  make dev-frontend      - 仅启动前端（端口8080）"
	@echo "  make build             - 构建整个项目"
	@echo "  make check             - 检查代码"
	@echo "  make test              - 运行测试"
	@echo "  make clean             - 清理构建产物"
	@echo "  make stop              - 停止所有服务"
	@echo ""
	@echo "二进制构建："
	@echo "  make host-libs         - 预编译 CLI 和后端共享的开发库"
	@echo "  make bin-cli           - 编译 CLI 二进制（sf-cli）"
	@echo "  make bin-backend       - 编译后端二进制（static-flow-backend）"
	@echo "  make bin-media         - 编译媒体服务二进制（static-flow-media）"
	@echo "  make bin-all           - 编译全部 Rust 二进制并导出到 ./bin"
	@echo "  make bin BIN=<name>    - 编译指定 package 二进制并导出到 ./bin"
	@echo "                           例如：make bin BIN=sf-cli"
	@echo ""

# 安装依赖
install:
	@echo "🔧 安装依赖..."
	@rustup target add wasm32-unknown-unknown
	@cargo install trunk --locked || true
	@cd crates/frontend && npm install
	@echo "✅ 依赖安装完成"

# 一键启动前后端
dev: dev-backend-build
	@echo "🚀 启动开发环境..."
	@trap 'make stop' EXIT; \
	$(MAKE) dev-backend-run & \
	sleep 3; \
	$(MAKE) dev-frontend & \
	wait

# 启动后端
dev-backend: dev-backend-build
	@$(MAKE) dev-backend-run

dev-backend-build:
	@scripts/build_host.sh backend

dev-backend-run:
	@echo "🔧 启动后端（http://localhost:3000）..."
	@[ -f crates/backend/.env ] || cp crates/backend/.env.example crates/backend/.env
	@RUST_LOG=info "$(CARGO_TARGET_ROOT)/debug/static-flow-backend"

# 启动前端
dev-frontend:
	@echo "🎨 启动前端（http://localhost:8080）..."
	@cd crates/frontend && trunk serve --open

# 构建项目（前端走自托管脚本，避免裸 trunk build --release 指向 localhost:3000/api）
build:
	@echo "📦 构建项目..."
	@scripts/build_host.sh both --release
	@$(CARGO) build --locked --workspace --release --exclude static-flow-lance \
		--exclude static-flow-store --exclude sf-cli --exclude static-flow-backend
	@bash scripts/build_frontend_selfhosted.sh
	@echo "✅ 构建完成"

# 检查代码
check:
	@$(CARGO) check --locked --workspace

# 运行测试
test:
	@$(CARGO) test --locked --workspace

# 清理
clean:
	@cargo clean
	@rm -rf crates/frontend/dist
	@rm -rf $(BIN_DIR)

# 停止服务
stop:
	@echo "🛑 停止服务..."
	@ps -axo pid=,command= | awk -v bin="$(CARGO_TARGET_ROOT)/debug/static-flow-backend" \
		'{pid=$$1; sub(/^[[:space:]]*[0-9]+[[:space:]]+/, ""); if ($$0 == bin) print pid}' | \
		while read -r pid; do kill -INT "$$pid" 2>/dev/null || true; done
	@-pkill -INT -f "trunk serve" 2>/dev/null || true
	@sleep 1
	@echo "✅ 已停止"

# 强制停止后端
kill-backend:
	@-pkill -9 -f "static-flow-backend" 2>/dev/null || true

# 强制停止前端
kill-frontend:
	@-pkill -9 -f "trunk serve" 2>/dev/null || true

# 格式化代码（禁止在根目录执行全局 cargo fmt，防止污染 deps/lance 与 deps/lancedb）
fmt:
	@echo "❌ 禁止在仓库根目录执行 cargo fmt / cargo fmt --all（保护 deps/lance 与 deps/lancedb）"
	@echo "   请仅对实际改动文件运行：rustfmt <changed_files...>"
	@exit 1

# Lint 检查
lint:
	@$(CARGO) clippy --locked --workspace --exclude static-flow-frontend --no-deps --all-targets -- -D warnings
	@$(CARGO) clippy --locked -p static-flow-frontend --no-deps --target wasm32-unknown-unknown -- -D warnings

# 完整检查
ci: lint test check
	@echo "✅ 所有检查通过"

# 编译指定 package 的 release binary，并导出到 ./bin
# 用法：make bin BIN=sf-cli
ifeq ($(BIN),sf-cli)
bin: bin-cli
else ifeq ($(BIN),static-flow-backend)
bin: bin-backend
else
bin:
	@if [ -z "$(BIN)" ]; then \
		echo "❌ 缺少 BIN 参数，用法：make bin BIN=<name>"; \
		echo "   示例：make bin BIN=sf-cli"; \
		exit 1; \
	fi
	@echo "📦 编译 $(BIN) ..."
	@$(CARGO) build --locked -p $(BIN) --release
	@mkdir -p "$(BIN_DIR)"
	@cp "$(TARGET_DIR)/$(BIN)" "$(BIN_DIR)/$(BIN)"
	@echo "✅ 输出: $(BIN_DIR)/$(BIN)"
endif

host-libs:
	@scripts/build_host.sh libs

# 编译 CLI binary
bin-cli:
	@echo "📦 编译 sf-cli ..."
	@scripts/build_host.sh cli --release
	@mkdir -p "$(BIN_DIR)"
	@cp "$(BACKEND_TARGET_DIR)/sf-cli" "$(BIN_DIR)/.sf-cli.tmp" && mv -f "$(BIN_DIR)/.sf-cli.tmp" "$(BIN_DIR)/sf-cli"
	@echo "✅ 输出: $(BIN_DIR)/sf-cli"

# 编译 backend binary (release-backend profile: keeps symbols for memory profiler)
bin-backend:
	@echo "📦 编译 static-flow-backend ..."
	@CARGO_BUILD_JOBS=1 scripts/build_host.sh backend --release
	@mkdir -p "$(BIN_DIR)"
	@tmp_bin="$(BIN_DIR)/.$(BACKEND_BIN_NAME).tmp"; \
	cp "$(BACKEND_TARGET_DIR)/static-flow-backend" "$$tmp_bin" && \
	mv -f "$$tmp_bin" "$(BIN_DIR)/$(BACKEND_BIN_NAME)"
	@echo "✅ 输出: $(BIN_DIR)/$(BACKEND_BIN_NAME)"

# 编译 media service binary (release-backend profile for consistency with backend deployments)
bin-media:
	@echo "📦 编译 static-flow-media ..."
	@$(CARGO) build --locked -p static-flow-media --profile release-backend
	@mkdir -p "$(BIN_DIR)"
	@cp "$(BACKEND_TARGET_DIR)/static-flow-media" "$(BIN_DIR)/$(MEDIA_BIN_NAME)"
	@echo "✅ 输出: $(BIN_DIR)/$(MEDIA_BIN_NAME)"

# 编译所有 Rust binary
bin-all: bin-cli bin-backend bin-media
	@echo "✅ 全部二进制已导出到 $(BIN_DIR)"
