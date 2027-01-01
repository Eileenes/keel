//! Chrome Design Mode 伴侣桥接模块
//!
//! 负责将 Chrome 扩展回传的视口 PNG 截图安全解码并隔离保存至 `/tmp/keel-design-<worktree_id>/`，
//! 绝不向目标 Git 工作区写入临时截图文件；同时构造结构化的页面修改提示词注入本地 Coding Agent。

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use keel_protocol::DesignContextPayload;

use crate::process_monitor::now_ms;

/// 截图 Base64 解码后的最大字节数上限（5 MiB）
pub const MAX_DESIGN_SCREENSHOT_BYTES: usize = 5 * 1024 * 1024;

/// 提示词中保留的 HTML 片段最大 Unicode 字符数
pub const MAX_DESIGN_HTML_CHARS: usize = 2000;

/// PNG Data URL 固定前缀
const PNG_DATA_URL_PREFIX: &str = "data:image/png;base64,";

/// PNG 文件头 8 字节魔数
const PNG_MAGIC_BYTES: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// 同一毫秒内并发保存时的防重名自增序号
static CAPTURE_SEQ: AtomicU64 = AtomicU64::new(0);

/// 将 Chrome 扩展上传的 `data:image/png;base64,...` 截图安全解码并写入 `/tmp/keel-design-<safe_wt_id>/capture-<ms>.png`
///
/// 安全约束：
/// 1. 严格校验 `data:image/png;base64,` 前缀；
/// 2. 严格限制解码大小不超过 5 MiB（超限立即中止解码并报错）；
/// 3. 严格校验 PNG 8 字节文件头魔数，拦截伪造或非 PNG 载荷；
/// 4. 清洗 `worktree_id` 防止路径穿越，且落盘目录完全隔离在 `/tmp`，绝不污染 Git 工作区。
pub fn save_design_screenshot(worktree_id: &str, data_url: &str) -> Result<PathBuf, String> {
    let trimmed = data_url.trim();
    let b64_body = trimmed
        .strip_prefix(PNG_DATA_URL_PREFIX)
        .ok_or_else(|| "截图 Data URL 必须以 `data:image/png;base64,` 开头".to_string())?;

    if b64_body.trim().is_empty() {
        return Err("截图 Base64 内容不能为空".to_string());
    }

    let png_bytes = decode_base64_with_limit(b64_body, MAX_DESIGN_SCREENSHOT_BYTES)?;
    if png_bytes.len() < PNG_MAGIC_BYTES.len() || png_bytes[..8] != PNG_MAGIC_BYTES {
        return Err("截图数据未通过 PNG 文件头魔数校验".to_string());
    }

    let safe_wt_id = sanitize_worktree_id(worktree_id);
    let dir = PathBuf::from(format!("/tmp/keel-design-{safe_wt_id}"));
    fs::create_dir_all(&dir)
        .map_err(|e| format!("创建临时截图目录 `{}` 失败: {e}", dir.display()))?;
    fs::set_permissions(&dir, Permissions::from_mode(0o700))
        .map_err(|e| format!("设置临时截图目录权限失败: {e}"))?;

    let ts = now_ms();
    let mut file_path = dir.join(format!("capture-{ts}.png"));
    if file_path.exists() {
        let seq = CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed);
        file_path = dir.join(format!("capture-{ts}-{seq}.png"));
    }

    fs::write(&file_path, &png_bytes)
        .map_err(|e| format!("写入临时截图 `{}` 失败: {e}", file_path.display()))?;
    fs::set_permissions(&file_path, Permissions::from_mode(0o600))
        .map_err(|e| format!("设置临时截图权限失败: {e}"))?;

    Ok(file_path)
}

/// 构造注入目标 Coding Agent 的结构化 Design Mode 修改指令
///
/// 会对 `html_snippet` 按 UTF-8 字符边界安全截断至 `2000` 个字符，避免超长 DOM 挤爆上下文或切碎多字节中文字符。
pub fn build_design_prompt(
    payload: &DesignContextPayload,
    screenshot_path: Option<&Path>,
) -> String {
    let mut lines: Vec<String> = Vec::with_capacity(32);
    lines.push("## Keel Chrome Design Mode 页面修改指令".to_string());
    lines.push(String::new());

    let page_url = if payload.page_url.trim().is_empty() {
        "（未提供 URL）"
    } else {
        payload.page_url.trim()
    };
    lines.push(format!("- 目标 Worktree: `{}`", payload.worktree_id));
    lines.push(format!("- 页面 URL: {page_url}"));
    lines.push(format!("- CSS 选择器: `{}`", payload.selector.trim()));

    if !payload.tag_name.trim().is_empty() {
        lines.push(format!("- 元素标签: `<{}>`", payload.tag_name.trim()));
    }
    if !payload.text_preview.trim().is_empty() {
        let (text_clean, text_truncated) = truncate_utf8_chars(payload.text_preview.trim(), 240);
        let suffix = if text_truncated { "..." } else { "" };
        lines.push(format!("- 元素文本预览: `{text_clean}{suffix}`"));
    }
    if let Some(rect) = &payload.rect {
        lines.push(format!(
            "- 元素尺寸与位置: {:.1}px × {:.1}px @ ({:.1}, {:.1})",
            rect.width, rect.height, rect.x, rect.y
        ));
    }
    if let Some(path) = screenshot_path {
        lines.push(format!("- 视口参考截图（临时隔离路径）: `{}`", path.display()));
    }

    lines.push(String::new());
    lines.push("### 用户修改要求".to_string());
    let note = payload.user_note.trim();
    lines.push(if note.is_empty() {
        "（用户未附加文字说明，请结合元素上下文与截图优化对应组件样式与交互）".to_string()
    } else {
        note.to_string()
    });

    if !payload.computed_styles.is_empty() {
        lines.push(String::new());
        lines.push("### 关键计算样式 (Computed Styles)".to_string());
        for (prop, val) in &payload.computed_styles {
            lines.push(format!("- `{prop}`: `{val}`"));
        }
    }

    if !payload.html_snippet.trim().is_empty() {
        let (truncated_html, was_truncated) =
            truncate_utf8_chars(payload.html_snippet.trim(), MAX_DESIGN_HTML_CHARS);
        lines.push(String::new());
        lines.push(if was_truncated {
            format!("### 元素 HTML 片段（已按 UTF-8 字符边界安全截断至 {MAX_DESIGN_HTML_CHARS} 字符）")
        } else {
            "### 元素 HTML 片段".to_string()
        });
        lines.push("```html".to_string());
        if was_truncated {
            lines.push(format!("{truncated_html}..."));
        } else {
            lines.push(truncated_html);
        }
        lines.push("```".to_string());
    }

    lines.push(String::new());
    lines.push(
        "请在当前 Worktree 对应的前端源码中定位该元素/组件，按上述要求完成代码修改并验证渲染与测试无误。"
            .to_string(),
    );

    lines.join("\n")
}

/// 按 Unicode 标量字符边界安全截断字符串（返回截断后内容及是否发生截断）
pub fn truncate_utf8_chars(s: &str, max_chars: usize) -> (String, bool) {
    match s.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => (s[..byte_idx].to_string(), true),
        None => (s.to_string(), false),
    }
}

/// 清洗 Worktree ID 用于构造 `/tmp/keel-design-<id>` 安全目录名（防止路径穿越）
fn sanitize_worktree_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "unknown".to_string()
    } else {
        trimmed.to_string()
    }
}

/// 轻量级标准 Base64 解码器，带严格字符校验与实时字节上限拦截
fn decode_base64_with_limit(input: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    // 先做粗略长度快速拒绝，避免处理恶意超大字符串（允许适量换行空白）
    let max_encoded_chars = max_bytes.div_ceil(3).saturating_mul(4);
    let compact_len = input.bytes().filter(|b| !b.is_ascii_whitespace()).count();
    if compact_len == 0 {
        return Err("Base64 数据为空".to_string());
    }
    if compact_len % 4 != 0 {
        return Err("Base64 长度不是 4 的整数倍".to_string());
    }
    if compact_len > max_encoded_chars.saturating_add(4) {
        return Err(format!(
            "截图大小超过 {} MiB 安全上限",
            max_bytes / (1024 * 1024)
        ));
    }

    let mut out = Vec::with_capacity((compact_len / 4) * 3);
    let mut quartet = [0u8; 4];
    let mut q_len = 0usize;
    let mut saw_padding = false;

    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        quartet[q_len] = b;
        q_len += 1;
        if q_len == 4 {
            if saw_padding {
                return Err("Base64 填充字符 `=` 只能出现在末尾".to_string());
            }
            let decoded_count = decode_quartet(quartet, &mut out, &mut saw_padding)?;
            if out.len() > max_bytes {
                return Err(format!(
                    "截图解码后大小超过 {} MiB 安全上限",
                    max_bytes / (1024 * 1024)
                ));
            }
            if decoded_count == 0 {
                return Err("Base64 包含全填充无效分组".to_string());
            }
            q_len = 0;
        }
    }

    if q_len != 0 {
        return Err("Base64 数据尾部不完整".to_string());
    }

    Ok(out)
}

fn decode_quartet(
    q: [u8; 4],
    out: &mut Vec<u8>,
    saw_padding: &mut bool,
) -> Result<usize, String> {
    let v0 = decode_b64_digit(q[0])?.ok_or_else(|| "Base64 首字符不能为 `=`".to_string())?;
    let v1 = decode_b64_digit(q[1])?.ok_or_else(|| "Base64 次字符不能为 `=`".to_string())?;
    let v2_opt = decode_b64_digit(q[2])?;
    let v3_opt = decode_b64_digit(q[3])?;

    match (v2_opt, v3_opt) {
        (Some(v2), Some(v3)) => {
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
            out.push((v2 << 6) | v3);
            Ok(3)
        }
        (Some(v2), None) => {
            *saw_padding = true;
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
            Ok(2)
        }
        (None, None) => {
            *saw_padding = true;
            out.push((v0 << 2) | (v1 >> 4));
            Ok(1)
        }
        (None, Some(_)) => Err("Base64 填充格式非法（`=` 后不能再出现数据字符）".to_string()),
    }
}

fn decode_b64_digit(b: u8) -> Result<Option<u8>, String> {
    match b {
        b'A'..=b'Z' => Ok(Some(b - b'A')),
        b'a'..=b'z' => Ok(Some(b - b'a' + 26)),
        b'0'..=b'9' => Ok(Some(b - b'0' + 52)),
        b'+' => Ok(Some(62)),
        b'/' => Ok(Some(63)),
        b'=' => Ok(None),
        _ => Err(format!("Base64 包含非法字符: 0x{b:02x}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keel_protocol::DesignElementRect;
    use std::collections::BTreeMap;

    /// 标准 1x1 透明 PNG 的 Base64 编码
    const VALID_1X1_PNG_BASE64: &str =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    fn encode_b64(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0];
            let b1 = chunk.get(1).copied().unwrap_or(0);
            let b2 = chunk.get(2).copied().unwrap_or(0);
            out.push(TABLE[(b0 >> 2) as usize] as char);
            out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(TABLE[(b2 & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
        }
        out
    }

    #[test]
    fn test_save_design_screenshot_valid_png_and_magic_check() {
        let wt_id = format!("unit-valid-{}", std::process::id());
        let data_url = format!("{PNG_DATA_URL_PREFIX}{VALID_1X1_PNG_BASE64}");
        let saved_path =
            save_design_screenshot(&wt_id, &data_url).expect("合法 PNG Data URL 应保存成功");

        assert!(saved_path.exists(), "截图文件应当存在于 /tmp 隔离目录");
        let path_str = saved_path.to_string_lossy();
        assert!(path_str.starts_with(&format!("/tmp/keel-design-{wt_id}/capture-")));
        assert!(path_str.ends_with(".png"));

        let content = fs::read(&saved_path).expect("读取保存的截图失败");
        assert!(content.len() > 8);
        assert_eq!(&content[..8], &PNG_MAGIC_BYTES);

        // 验证 worktree_id 中的路径穿越字符会被安全清洗
        let traversal_path =
            save_design_screenshot("../evil/../../wt", &data_url).expect("清洗后的 ID 应成功落盘");
        let traversal_str = traversal_path.to_string_lossy();
        assert!(
            traversal_str.starts_with("/tmp/keel-design-evil_______wt/"),
            "路径穿越字符应当被安全清洗，实际: {traversal_str}"
        );
        assert!(!traversal_str.contains(".."));

        // 清理测试生成的临时目录
        if let Some(parent) = saved_path.parent() {
            let _ = fs::remove_dir_all(parent);
        }
        if let Some(parent) = traversal_path.parent() {
            let _ = fs::remove_dir_all(parent);
        }
    }

    #[test]
    fn test_save_design_screenshot_rejects_fake_and_non_png() {
        // 1. 错误 MIME 前缀
        let err_mime = save_design_screenshot("wt-test", "data:image/jpeg;base64,/9j/4AAQ");
        assert!(err_mime.is_err());

        // 2. 合法 Base64 但内容不是 PNG 魔数（伪造载荷）
        let fake_b64 = encode_b64(b"<html><script>alert(1)</script></html>");
        let err_magic =
            save_design_screenshot("wt-test", &format!("{PNG_DATA_URL_PREFIX}{fake_b64}"));
        assert!(
            err_magic.as_ref().is_err_and(|m| m.contains("魔数")),
            "伪造非 PNG 内容应当被魔数校验拦截，实际: {err_magic:?}"
        );

        // 3. 含非法字符的 Base64
        let err_chars = save_design_screenshot("wt-test", &format!("{PNG_DATA_URL_PREFIX}@@@@"));
        assert!(err_chars.is_err());
    }

    #[test]
    fn test_save_design_screenshot_rejects_oversized_payload() {
        // 构造超过 5 MiB 的伪造 PNG 字节流（前 8 字节合法 PNG 魔数 + 大量填充字节）
        let mut oversized = Vec::with_capacity(MAX_DESIGN_SCREENSHOT_BYTES + 128);
        oversized.extend_from_slice(&PNG_MAGIC_BYTES);
        oversized.resize(MAX_DESIGN_SCREENSHOT_BYTES + 128, 0x41);
        let b64 = encode_b64(&oversized);

        let res = save_design_screenshot("wt-oversize", &format!("{PNG_DATA_URL_PREFIX}{b64}"));
        assert!(
            res.as_ref().is_err_and(|m| m.contains("上限")),
            "超过 5 MiB 的截图必须被拒绝，实际: {res:?}"
        );
    }

    #[test]
    fn test_build_design_prompt_utf8_safe_truncation() {
        // 构造 2500 个多字节中文与 Emoji 字符混合 HTML，验证精确按 2000 个 UTF-8 字符边界安全截断
        let long_cn = "<div>中文样式测试🚀".to_string() + &"测".repeat(2490) + "</div>";
        assert!(long_cn.chars().count() > MAX_DESIGN_HTML_CHARS);

        let mut styles = BTreeMap::new();
        styles.insert("background-color".to_string(), "rgb(16, 185, 129)".to_string());
        styles.insert("border-radius".to_string(), "12px".to_string());

        let payload = DesignContextPayload {
            worktree_id: "wt-ui-1".to_string(),
            page_url: "http://127.0.0.1:14010/settings".to_string(),
            selector: "button.save-btn".to_string(),
            tag_name: "button".to_string(),
            text_preview: "保存配置".to_string(),
            rect: Some(DesignElementRect {
                x: 24.0,
                y: 88.5,
                width: 120.0,
                height: 36.0,
            }),
            computed_styles: styles,
            html_snippet: long_cn,
            screenshot_data_url: None,
            user_note: "把保存按钮改成祖母绿圆角并增加阴影".to_string(),
        };

        let shot = Path::new("/tmp/keel-design-wt-ui-1/capture-123.png");
        let prompt = build_design_prompt(&payload, Some(shot));

        assert!(prompt.contains("http://127.0.0.1:14010/settings"));
        assert!(prompt.contains("button.save-btn"));
        assert!(prompt.contains("120.0px × 36.0px @ (24.0, 88.5)"));
        assert!(prompt.contains("background-color"));
        assert!(prompt.contains("rgb(16, 185, 129)"));
        assert!(prompt.contains("/tmp/keel-design-wt-ui-1/capture-123.png"));
        assert!(prompt.contains("把保存按钮改成祖母绿圆角并增加阴影"));
        assert!(prompt.contains("安全截断至 2000 字符"));
        assert!(!prompt.contains("</div>"), "截断后末尾的 </div> 不应被保留");

        // 提取代码块验证内部恰好为 2000 个字符 + "..."
        let html_start = prompt.find("```html\n").unwrap() + "```html\n".len();
        let html_end = prompt[html_start..].find("\n```").unwrap() + html_start;
        let inner = &prompt[html_start..html_end];
        assert!(inner.ends_with("..."));
        let without_dots = inner.strip_suffix("...").unwrap();
        assert_eq!(without_dots.chars().count(), MAX_DESIGN_HTML_CHARS);
    }
}
