#!/usr/bin/env bash
# Keel 一键编译与安装脚本（macOS 安装 /Applications/Keel.app + 软链 keel CLI；Linux 安装无头 Daemon/CLI）
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SKIP_BUILD=0
BIN_DIR="${KEEL_INSTALL_BIN_DIR:-${HOME}/.local/bin}"
APP_DEST="${KEEL_APP_DEST:-/Applications/Keel.app}"

for arg in "$@"; do
  case "$arg" in
    --skip-build)
      SKIP_BUILD=1
      ;;
    -h|--help)
      echo "用法: bash scripts/install.sh [--skip-build]"
      echo "  --skip-build  跳过编译，直接安装已生成的产物"
      exit 0
      ;;
    *)
      echo "未知参数: $arg" >&2
      exit 1
      ;;
  esac
done

require_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "缺少必要依赖: $1，请先安装后重试。" >&2
    exit 1
  fi
}

OS_NAME="$(uname -s)"
mkdir -p "$BIN_DIR"

if [[ "$OS_NAME" == "Darwin" ]]; then
  if [[ "$SKIP_BUILD" -eq 0 ]]; then
    require_cmd cargo
    require_cmd pnpm
    require_cmd swift
    echo "==> 编译并打包 Keel.app（macOS Release）..."
    (cd "$ROOT_DIR" && make bundle-app)
  fi

  SRC_APP="${ROOT_DIR}/build/Keel.app"
  if [[ ! -d "$SRC_APP" ]]; then
    echo "未找到 ${SRC_APP}，请先运行 make bundle-app" >&2
    exit 1
  fi

  echo "==> 安装应用至 ${APP_DEST}..."
  rm -rf "$APP_DEST"
  cp -R "$SRC_APP" "$APP_DEST"

  ln -sf "${APP_DEST}/Contents/Resources/bin/keel" "${BIN_DIR}/keel"
  ln -sf "${APP_DEST}/Contents/Resources/bin/keel-daemon" "${BIN_DIR}/keel-daemon"

  echo "安装完成："
  echo "  • macOS 应用: ${APP_DEST}"
  echo "  • 命令行工具: ${BIN_DIR}/keel"
  echo "  • 后台守护进程: ${BIN_DIR}/keel-daemon"
  echo "提示：请确保 ${BIN_DIR} 已加入你的 PATH，执行 open \"${APP_DEST}\" 即可启动。"
else
  if [[ "$SKIP_BUILD" -eq 0 ]]; then
    require_cmd cargo
    echo "==> 编译 Linux 无头控制面 keel-daemon 与 keel CLI（Release）..."
    (cd "$ROOT_DIR" && make build-daemon)
  fi

  cp "${ROOT_DIR}/target/release/keel" "${BIN_DIR}/keel"
  cp "${ROOT_DIR}/target/release/keel-daemon" "${BIN_DIR}/keel-daemon"
  chmod +x "${BIN_DIR}/keel" "${BIN_DIR}/keel-daemon"

  echo "安装完成（Linux 无头模式）："
  echo "  • 命令行工具: ${BIN_DIR}/keel"
  echo "  • 后台守护进程: ${BIN_DIR}/keel-daemon"
fi
