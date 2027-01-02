#!/usr/bin/env bash
# 打包组装 Keel macOS 应用包 (build/Keel.app)
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_DIR="${ROOT_DIR}/build/Keel.app"
CONTENTS_DIR="${APP_DIR}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"
BIN_DIR="${RESOURCES_DIR}/bin"
WEB_RES_DIR="${RESOURCES_DIR}/web-ui"

DAEMON_BIN="${ROOT_DIR}/target/release/keel-daemon"
CLI_BIN="${ROOT_DIR}/target/release/keel"
MACOS_BIN="${ROOT_DIR}/apps/macos/.build/release/KeelApp"
WEB_DIST_DIR="${ROOT_DIR}/apps/web-ui/dist"

echo "==> 校验构建产物是否存在..."
for required_file in "${DAEMON_BIN}" "${CLI_BIN}" "${MACOS_BIN}"; do
    if [[ ! -f "${required_file}" ]]; then
        echo "错误：缺少必需的二进制产物 ${required_file}" >&2
        exit 1
    fi
done

if [[ ! -d "${WEB_DIST_DIR}" ]]; then
    echo "错误：缺少 Web UI 构建目录 ${WEB_DIST_DIR}" >&2
    exit 1
fi

echo "==> 初始化 ${APP_DIR} 目录结构..."
rm -rf "${APP_DIR}"
mkdir -p "${MACOS_DIR}" "${BIN_DIR}" "${WEB_RES_DIR}"

# 复制主应用二进制及伴随命令行工具
cp -f "${MACOS_BIN}" "${MACOS_DIR}/KeelApp"
chmod +x "${MACOS_DIR}/KeelApp"

cp -f "${DAEMON_BIN}" "${BIN_DIR}/keel-daemon"
chmod +x "${BIN_DIR}/keel-daemon"

cp -f "${CLI_BIN}" "${BIN_DIR}/keel"
chmod +x "${BIN_DIR}/keel"

# 复制 Web UI 静态资源
cp -R "${WEB_DIST_DIR}/." "${WEB_RES_DIR}/"

# 复制 macOS 品牌图标包 (Keel.icns)
ICON_ICNS="${ROOT_DIR}/assets/brand/Keel.icns"
if [[ -f "${ICON_ICNS}" ]]; then
    echo "==> 复制应用图标: Keel.icns"
    cp -f "${ICON_ICNS}" "${RESOURCES_DIR}/Keel.icns"
else
    echo "警告：未找到品牌图标 ${ICON_ICNS}，请运行 node scripts/generate_brand_icons.mjs" >&2
fi

# 复制 libghostty 或 SwiftPM 可能产生的 .bundle 资源到 Contents/Resources/
# 注意：.build/release 是符号链接，必须使用 find -L 才能穿透找到 GhosttyKit_GhosttyTerminal.bundle
SWIFT_RELEASE_DIR="${ROOT_DIR}/apps/macos/.build/release"
if [[ -d "${SWIFT_RELEASE_DIR}" ]]; then
    while IFS= read -r -d '' bundle_path; do
        bundle_name="$(basename "${bundle_path}")"
        echo "==> 复制资源 bundle: ${bundle_name}"
        cp -R "${bundle_path}" "${RESOURCES_DIR}/${bundle_name}"
    done < <(find -L "${SWIFT_RELEASE_DIR}" -maxdepth 2 -name "*.bundle" -print0)
fi

# 检查显式放置的 libghostty 资源目录或框架（如存在）
GHOSTTY_RES_DIR="${ROOT_DIR}/apps/macos/Vendor/Ghostty/Resources"
if [[ -d "${GHOSTTY_RES_DIR}" ]]; then
    echo "==> 复制 libghostty 附加资源..."
    cp -R "${GHOSTTY_RES_DIR}/." "${RESOURCES_DIR}/"
fi

# 生成标准 Info.plist
cat > "${CONTENTS_DIR}/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleExecutable</key>
    <string>KeelApp</string>
    <key>CFBundleIconFile</key>
    <string>Keel</string>
    <key>CFBundleIconName</key>
    <string>Keel</string>
    <key>CFBundleIdentifier</key>
    <string>dev.keel.app</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Keel</string>
    <key>CFBundleDisplayName</key>
    <string>Keel</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
    <key>NSSpeechRecognitionUsageDescription</key>
    <string>Keel 使用 macOS 原生语音识别将全局浮动栏中的语音指令本地转写为开发与桌面控制命令。</string>
    <key>NSMicrophoneUsageDescription</key>
    <string>Keel 需要访问麦克风以支持全局浮动栏中的按住或切换语音输入功能。</string>
    <key>NSAppleEventsUsageDescription</key>
    <string>Keel 需要使用 Apple Events 协同调度受信任的桌面应用与终端工作区（受 KeelDive 隐私黑名单与急停护栏保护）。</string>
</dict>
</plist>
EOF

echo "==> 打包完成：${APP_DIR}"
