# Keel 构建与验证 Makefile
SHELL := /bin/bash

.PHONY: build-daemon build-web build-macos bundle-app install-app test check-security clean

## 编译 Rust 守护进程与 CLI（Release 模式）
build-daemon:
	cargo build --release -p keel-daemon -p keel-cli

## 编译 Web UI 前端产物
build-web:
	cd apps/web-ui && pnpm install && pnpm build

## 编译 macOS 原生客户端（Swift Release 模式）
build-macos:
	cd apps/macos && swift build -c release

## 打包组装标准 macOS 应用包 build/Keel.app
bundle-app: build-daemon build-web build-macos
	bash scripts/bundle_macos.sh

## 一键安装 Keel.app 至 /Applications 并将 keel / keel-daemon 软链至 ~/.local/bin
install-app: bundle-app
	bash scripts/install.sh --skip-build

## 运行全量测试：Rust 工作区测试、Web 类型检查/构建、Swift 测试（若对应目录存在）
test:
	cargo test --workspace
	@if [ -f "apps/web-ui/package.json" ]; then \
		echo "==> 运行 Web UI typecheck 与 build"; \
		cd apps/web-ui && pnpm install --frozen-lockfile || pnpm install; \
		if pnpm run | grep -q "typecheck"; then pnpm run typecheck; fi; \
		pnpm build; \
	fi
	@if [ -f "apps/macos/Package.swift" ]; then \
		echo "==> 运行 macOS Swift 测试"; \
		cd apps/macos && swift test; \
	fi
	@if [ -f "extensions/chrome-design-mode/test/inspector.test.mjs" ]; then \
		echo "==> 运行 Chrome Design Mode 扩展单元测试"; \
		node --test extensions/chrome-design-mode/test/inspector.test.mjs; \
	fi

## 安全基线检查：确认运行中的 keel 进程监听端口数为 0，且 UDS socket 文件权限严格为 600
check-security:
	@echo "==> 检查运行中的 keel / keel-daemon 进程监听的 TCP/UDP 端口数..."
	@pids=$$(pgrep -x "keel-daemon" || true); \
	if [ -n "$$pids" ]; then \
		ports=$$(lsof -nP -a -p $$(echo "$$pids" | tr '\n' ',' | sed 's/,$$//') -iTCP -sTCP:LISTEN 2>/dev/null | tail -n +2 | wc -l | tr -d ' '); \
		if [ "$$ports" -ne 0 ]; then \
			echo "安全检查失败：发现 $$ports 个监听端口！"; \
			exit 1; \
		fi; \
		echo "通过：keel-daemon 监听端口数为 0"; \
	else \
		echo "提示：未检测到运行中的 keel-daemon 进程"; \
	fi
	@echo "==> 检查 UDS socket 文件权限（必须为 600）..."
	@found=0; \
	for sock in "$${HOME}/Library/Application Support/Keel/"*.sock "$${HOME}/.keel/"*.sock /tmp/keel*.sock; do \
		if [ -S "$$sock" ]; then \
			found=1; \
			perm=$$(stat -f "%Lp" "$$sock"); \
			if [ "$$perm" != "600" ]; then \
				echo "安全检查失败：$$sock 权限为 $$perm（期望 600）"; \
				exit 1; \
			fi; \
			echo "通过：$$sock 权限为 600"; \
		fi; \
	done; \
	if [ "$$found" -eq 0 ]; then \
		echo "提示：当前未发现运行中的 .sock 文件"; \
	fi

## 清理全部构建产物
clean:
	cargo clean
	rm -rf build/
	rm -rf apps/web-ui/dist apps/web-ui/.vite
	rm -rf apps/macos/.build
