//! 真实 Token 用量与 USD 成本实时解析器
//!
//! 职责：
//! - 零 regex 开销剥离 PTY 终端中的 ANSI CSI / OSC / DCS / ESC 转义序列；
//! - 增量缓冲 PTY 字节流并解析 Claude Code、Codex CLI、Aider、OpenCode、Gemini CLI
//!   常见输出行及隔离 Hook / ACP 结构化 JSON；
//! - 采用单调取最大值（`max`）防止重复打印累计统计行导致翻倍；
//! - 未显式给出 `$` 金额时，按内置模型单价表自动估算 `estimated_cost_usd`。

use std::time::Instant;

use keel_protocol::{AgentKind, CostSource, SessionCostUsage};
use serde_json::Value;

use crate::process_monitor::now_ms;

/// 单个未换行缓冲的最大保护上限（32 KiB），避免异常超长行无限占内存
const MAX_PENDING_LINE_BYTES: usize = 32 * 1024;

/// 超过该静默时长（毫秒）仍未换行的残留片段将自动冲刷解析一次
const PARTIAL_FLUSH_SILENCE_MS: u128 = 250;

/// 剥离字符串中的 ANSI CSI / OSC / DCS / ESC 控制转义序列（保留普通文本与换行）
pub fn strip_ansi(input: &str) -> String {
    strip_ansi_internal(input, false)
}

/// 剥离 ANSI 转义序列，同时将 TUI 常见光标换行/清屏控制符转为 `\n` 以便行解析
fn strip_ansi_with_tui_breaks(input: &str) -> String {
    strip_ansi_internal(input, true)
}

fn strip_ansi_internal(input: &str, tui_breaks: bool) -> String {
    let bytes = input.as_bytes();
    if !bytes.contains(&0x1b) {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len());
    let len = bytes.len();
    let mut i = 0;
    let mut copy_start = 0;

    while i < len {
        if bytes[i] != 0x1b {
            i += 1;
            continue;
        }

        if i > copy_start {
            out.push_str(&input[copy_start..i]);
        }

        match bytes.get(i + 1).copied() {
            // CSI 序列: ESC [ ... <0x40..=0x7e>
            Some(b'[') => {
                let mut j = i + 2;
                while j < len && !(0x40..=0x7e).contains(&bytes[j]) {
                    j += 1;
                }
                if j < len {
                    if tui_breaks {
                        match bytes[j] {
                            b'H' | b'f' | b'E' | b'F' | b'J' => out.push('\n'),
                            b'C' => out.push(' '),
                            _ => {}
                        }
                    }
                    i = j + 1;
                } else {
                    i = len;
                }
            }
            // OSC / DCS / SOS / PM / APC 序列: 直到 BEL (0x07) 或 ST (ESC \)
            Some(b']') | Some(b'P') | Some(b'X') | Some(b'^') | Some(b'_') => {
                let mut j = i + 2;
                while j < len {
                    if bytes[j] == 0x07 {
                        j += 1;
                        break;
                    }
                    if bytes[j] == 0x1b && bytes.get(j + 1).copied() == Some(b'\\') {
                        j += 2;
                        break;
                    }
                    j += 1;
                }
                i = j;
            }
            // 3 字节字符集/双字符转义序列: ESC ( X / ESC ) X 等
            Some(b'(') | Some(b')') | Some(b'*') | Some(b'+') | Some(b'-') | Some(b'.')
            | Some(b'/') | Some(b'#') | Some(b' ') => {
                i = (i + 3).min(len);
            }
            // 2 字节转义序列: ESC = / ESC > / ESC M 等
            Some(_) => {
                i = (i + 2).min(len);
            }
            None => {
                i = len;
            }
        }
        copy_start = i;
    }

    if copy_start < len {
        out.push_str(&input[copy_start..]);
    }
    out
}

/// 解析带千分位逗号或 `k` / `m` 缩写的 Token 数量（例如 `12,450`、`12.4k`、`1.2m`）
pub fn parse_human_number(raw: &str) -> Option<u64> {
    let trimmed = raw.trim().trim_matches(|c: char| {
        matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '"' | '\'' | ';')
    });
    let trimmed = trimmed.trim_end_matches(['.', ',']);
    if trimmed.is_empty() {
        return None;
    }

    let (num_part, multiplier) = if let Some(prefix) = trimmed.strip_suffix(['k', 'K']) {
        (prefix, 1_000.0)
    } else if let Some(prefix) = trimmed.strip_suffix(['m', 'M']) {
        (prefix, 1_000_000.0)
    } else if let Some(prefix) = trimmed.strip_suffix(['b', 'B']) {
        (prefix, 1_000_000_000.0)
    } else {
        (trimmed, 1.0)
    };

    let clean = num_part.trim().replace(',', "");
    if clean.is_empty() {
        return None;
    }
    // 校验仅包含数字与至多一个小数点，避免误匹配版本号或乱码串
    let mut dot_count = 0u8;
    let mut has_digit = false;
    for ch in clean.chars() {
        if ch.is_ascii_digit() {
            has_digit = true;
        } else if ch == '.' {
            dot_count += 1;
            if dot_count > 1 {
                return None;
            }
        } else {
            return None;
        }
    }
    if !has_digit {
        return None;
    }

    let val: f64 = clean.parse().ok()?;
    if !val.is_finite() || val < 0.0 {
        return None;
    }
    let scaled = (val * multiplier).round();
    if !scaled.is_finite() || scaled < 0.0 {
        return None;
    }
    Some(scaled as u64)
}

/// 按单个会话维护增量 PTY 行缓冲与单调累计成本状态
#[derive(Debug, Clone)]
pub struct SessionCostParser {
    usage: SessionCostUsage,
    raw_pending: Vec<u8>,
    explicit_input_tokens: u64,
    explicit_output_tokens: u64,
    observed_total_tokens: u64,
    explicit_cost_usd: Option<f64>,
    last_partial_at: Option<Instant>,
    has_observed_any: bool,
}

impl SessionCostParser {
    /// 创建指定会话的成本解析器
    pub fn new(session_id: impl Into<String>, worktree_id: impl Into<String>, agent_kind: AgentKind) -> Self {
        Self {
            usage: SessionCostUsage {
                session_id: session_id.into(),
                worktree_id: worktree_id.into(),
                agent_kind,
                input_tokens: 0,
                output_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                estimated_cost_usd: 0.0,
                model_hint: None,
                source: CostSource::Estimated,
                updated_at: now_ms(),
            },
            raw_pending: Vec::new(),
            explicit_input_tokens: 0,
            explicit_output_tokens: 0,
            observed_total_tokens: 0,
            explicit_cost_usd: None,
            last_partial_at: None,
            has_observed_any: false,
        }
    }

    /// 读取当前最新的会话成本快照
    pub fn usage(&self) -> &SessionCostUsage {
        &self.usage
    }

    /// 是否已经采集到有效 Token 或费用数据
    pub fn has_data(&self) -> bool {
        self.has_observed_any
    }

    /// 喂入 PTY 增量原始字节流，若解析后用量发生变化则返回最新 `SessionCostUsage`
    pub fn feed_pty_bytes(&mut self, bytes: &[u8]) -> Option<SessionCostUsage> {
        if bytes.is_empty() {
            return None;
        }
        self.raw_pending.extend_from_slice(bytes);
        self.last_partial_at = Some(Instant::now());

        let mut changed = false;
        if let Some(last_break) = self.raw_pending.iter().rposition(|&b| b == b'\n' || b == b'\r') {
            let complete: Vec<u8> = self.raw_pending.drain(..=last_break).collect();
            if self.raw_pending.is_empty() {
                self.last_partial_at = None;
            }
            let text = String::from_utf8_lossy(&complete);
            let cleaned = strip_ansi_with_tui_breaks(&text);
            for line in cleaned.split(['\n', '\r']) {
                if self.parse_line_internal(line, CostSource::OutputParser) {
                    changed = true;
                }
            }
        } else if self.raw_pending.len() >= MAX_PENDING_LINE_BYTES {
            // 超长未换行输出强制冲刷，防止内存无限膨胀
            if self.flush_pending().is_some() {
                changed = true;
            }
        }

        if changed {
            Some(self.usage.clone())
        } else {
            None
        }
    }

    /// 当残留半行在静默窗口后仍未收到换行符时冲刷解析（由后台 200ms 轮询调用）
    pub fn flush_if_stale(&mut self) -> Option<SessionCostUsage> {
        let ts = self.last_partial_at?;
        if ts.elapsed().as_millis() < PARTIAL_FLUSH_SILENCE_MS {
            return None;
        }
        self.flush_pending()
    }

    /// 强制冲刷残留行缓冲（例如进程退出或测试边界时）
    pub fn flush_pending(&mut self) -> Option<SessionCostUsage> {
        if self.raw_pending.is_empty() {
            return None;
        }
        let pending = std::mem::take(&mut self.raw_pending);
        self.last_partial_at = None;
        let text = String::from_utf8_lossy(&pending);
        let cleaned = strip_ansi_with_tui_breaks(&text);
        let mut changed = false;
        for line in cleaned.split(['\n', '\r']) {
            if self.parse_line_internal(line, CostSource::OutputParser) {
                changed = true;
            }
        }
        if changed {
            Some(self.usage.clone())
        } else {
            None
        }
    }

    /// 直接喂入一行（或带 ANSI 颜色的文本片段）进行解析
    pub fn feed_line(&mut self, line: &str) -> Option<SessionCostUsage> {
        let cleaned = strip_ansi_with_tui_breaks(line);
        let mut changed = false;
        for seg in cleaned.split(['\n', '\r']) {
            if self.parse_line_internal(seg, CostSource::OutputParser) {
                changed = true;
            }
        }
        if changed {
            Some(self.usage.clone())
        } else {
            None
        }
    }

    /// 从 Hook 或 ACP 结构化 JSON 提取 Token、费用与模型信息（默认自动识别或归类为 `Hook`）
    pub fn feed_structured_json(&mut self, val: &Value) -> Option<SessionCostUsage> {
        let inferred_source = if val.get("jsonrpc").is_some()
            || val.get("sessionUpdate").is_some()
            || val.pointer("/params/update").is_some()
        {
            CostSource::Acp
        } else {
            CostSource::Hook
        };
        self.feed_structured_json_with_source(val, inferred_source)
    }

    /// 使用指定来源标识从结构化 JSON 提取 Token、费用与模型信息
    pub fn feed_structured_json_with_source(
        &mut self,
        val: &Value,
        source: CostSource,
    ) -> Option<SessionCostUsage> {
        let mut extracted = ExtractedMetrics::default();
        extract_metrics_from_json(val, &mut extracted, 0);

        // 若存在嵌套 JSON 字符串或文本 payload，顺带尝试解析
        if let Some(payload_str) = val.get("payload").and_then(|v| v.as_str()) {
            let trimmed = payload_str.trim();
            if trimmed.starts_with('{') {
                if let Ok(nested) = serde_json::from_str::<Value>(trimmed) {
                    extract_metrics_from_json(&nested, &mut extracted, 1);
                }
            } else if !trimmed.is_empty() {
                let _ = self.parse_line_internal(trimmed, source);
            }
        }

        if self.apply_extracted(extracted, source) {
            Some(self.usage.clone())
        } else {
            None
        }
    }

    /// 解析单行已剥离 ANSI 的文本
    fn parse_line_internal(&mut self, raw_line: &str, source: CostSource) -> bool {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            return false;
        }
        let lower = trimmed.to_ascii_lowercase();

        // 快速剪枝：与 Token / 费用 / 模型均无关的行直接跳过
        let might_contain_usage = lower.contains("cost")
            || lower.contains("token")
            || lower.contains("input")
            || lower.contains("output")
            || lower.contains("cache")
            || lower.contains("sent")
            || lower.contains("received")
            || lower.contains("prompt")
            || lower.contains("completion")
            || lower.contains("candidates");
        if !might_contain_usage {
            return false;
        }

        let mut extracted = ExtractedMetrics {
            model_hint: detect_model_hint(&lower),
            ..Default::default()
        };

        // 1. 提取键值型 Token 指标（如 `input: 12.4k`、`input_tokens=12400`、`tokens used: 24,000`）
        extract_kv_tokens(trimmed, &lower, &mut extracted);

        // 2. 提取值在标签前的 Token 指标（如 `4.5k sent`、`1.2k received`、`12.4k input`）
        extract_prefix_tokens(trimmed, &lower, &mut extracted);

        // 3. 提取显式美元成本（如 `Total cost: $0.142`、`Cost: $0.03`、`($0.142)`）
        extract_usd_costs(trimmed, &lower, &mut extracted);

        self.apply_extracted(extracted, source)
    }

    /// 将提取到的增量指标以单调取最大值方式合并到当前会话账单
    fn apply_extracted(&mut self, extracted: ExtractedMetrics, source: CostSource) -> bool {
        let prev_input = self.usage.input_tokens;
        let prev_output = self.usage.output_tokens;
        let prev_cache_read = self.usage.cache_read_tokens;
        let prev_cache_write = self.usage.cache_write_tokens;
        let prev_cost = self.usage.estimated_cost_usd;
        let prev_model = self.usage.model_hint.clone();
        let prev_source = self.usage.source;

        let mut any_metric = false;

        if let Some(v) = extracted.input_tokens {
            if v > 0 {
                self.explicit_input_tokens = self.explicit_input_tokens.max(v);
                any_metric = true;
            }
        }
        if let Some(v) = extracted.output_tokens {
            if v > 0 {
                self.explicit_output_tokens = self.explicit_output_tokens.max(v);
                any_metric = true;
            }
        }
        if let Some(v) = extracted.cache_read_tokens {
            if v > 0 {
                self.usage.cache_read_tokens = self.usage.cache_read_tokens.max(v);
                any_metric = true;
            }
        }
        if let Some(v) = extracted.cache_write_tokens {
            if v > 0 {
                self.usage.cache_write_tokens = self.usage.cache_write_tokens.max(v);
                any_metric = true;
            }
        }
        if let Some(v) = extracted.total_tokens {
            if v > 0 {
                self.observed_total_tokens = self.observed_total_tokens.max(v);
                any_metric = true;
            }
        }
        if let Some(usd) = extracted.cost_usd {
            if usd.is_finite() && usd > 0.0 {
                let rounded = round_usd(usd);
                self.explicit_cost_usd = Some(
                    self.explicit_cost_usd
                        .map(|prev| prev.max(rounded))
                        .unwrap_or(rounded),
                );
                any_metric = true;
            }
        }

        if let Some(model) = extracted.model_hint {
            if self.usage.model_hint.is_none() || self.usage.model_hint.as_deref() != Some(&model) {
                self.usage.model_hint = Some(model);
            }
        }

        if !any_metric {
            // 若仅更新了 model_hint 而没有任何 Token 或费用，不触发 CostUpdated 事件
            self.usage.model_hint = prev_model;
            return false;
        }

        // 若已观测到显式 input/output 拆分，则优先以显式为准；
        // 否则（如 Codex 仅输出 `tokens used: 24,000`），按 80% input / 20% output 拆账且保证总额守恒。
        if self.explicit_input_tokens > 0 || self.explicit_output_tokens > 0 {
            self.usage.input_tokens = self.explicit_input_tokens;
            self.usage.output_tokens = self.explicit_output_tokens;
        } else if self.observed_total_tokens > 0 {
            let inferred_in = self.observed_total_tokens.saturating_mul(4) / 5;
            let inferred_out = self.observed_total_tokens.saturating_sub(inferred_in);
            self.usage.input_tokens = self.usage.input_tokens.max(inferred_in);
            self.usage.output_tokens = self.usage.output_tokens.max(inferred_out);
        }

        // 优先使用显式解析出的美元金额；未提供时按内置模型单价表自动估算
        self.usage.estimated_cost_usd = if let Some(explicit_usd) = self.explicit_cost_usd {
            explicit_usd
        } else {
            estimate_cost_usd(
                self.usage.agent_kind,
                self.usage.model_hint.as_deref(),
                self.usage.input_tokens,
                self.usage.output_tokens,
                self.usage.cache_read_tokens,
                self.usage.cache_write_tokens,
            )
        };

        self.usage.source = source;
        self.has_observed_any = true;

        let changed = self.usage.input_tokens != prev_input
            || self.usage.output_tokens != prev_output
            || self.usage.cache_read_tokens != prev_cache_read
            || self.usage.cache_write_tokens != prev_cache_write
            || (self.usage.estimated_cost_usd - prev_cost).abs() > 1e-9
            || self.usage.model_hint != prev_model
            || self.usage.source != prev_source;

        if changed {
            self.usage.updated_at = now_ms();
        }
        changed
    }
}

/// 单行/单条 JSON 提取出的临时指标集合
#[derive(Debug, Default)]
struct ExtractedMetrics {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_tokens: Option<u64>,
    cache_write_tokens: Option<u64>,
    total_tokens: Option<u64>,
    cost_usd: Option<f64>,
    model_hint: Option<String>,
}

impl ExtractedMetrics {
    fn merge_max_input(&mut self, v: u64) {
        self.input_tokens = Some(self.input_tokens.map_or(v, |p| p.max(v)));
    }
    fn merge_max_output(&mut self, v: u64) {
        self.output_tokens = Some(self.output_tokens.map_or(v, |p| p.max(v)));
    }
    fn merge_max_cache_read(&mut self, v: u64) {
        self.cache_read_tokens = Some(self.cache_read_tokens.map_or(v, |p| p.max(v)));
    }
    fn merge_max_cache_write(&mut self, v: u64) {
        self.cache_write_tokens = Some(self.cache_write_tokens.map_or(v, |p| p.max(v)));
    }
    fn merge_max_total(&mut self, v: u64) {
        self.total_tokens = Some(self.total_tokens.map_or(v, |p| p.max(v)));
    }
    fn merge_max_cost(&mut self, v: f64) {
        if v.is_finite() && v > 0.0 {
            self.cost_usd = Some(self.cost_usd.map_or(v, |p| p.max(v)));
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum TokenField {
    Input,
    Output,
    CacheRead,
    CacheWrite,
    Total,
}

/// 键值型 Token 关键词匹配表（必须按长度降序排列以确保最精确前缀优先匹配）
const KV_TOKEN_PATTERNS: &[(&str, TokenField)] = &[
    ("cache_creation_input_tokens", TokenField::CacheWrite),
    ("cache_creation_tokens", TokenField::CacheWrite),
    ("cache creation tokens", TokenField::CacheWrite),
    ("cache_read_input_tokens", TokenField::CacheRead),
    ("cached_content_token_count", TokenField::CacheRead),
    ("cache_read_tokens", TokenField::CacheRead),
    ("cache read tokens", TokenField::CacheRead),
    ("cache_write_tokens", TokenField::CacheWrite),
    ("cache write tokens", TokenField::CacheWrite),
    ("cached_input_tokens", TokenField::CacheRead),
    ("candidates_token_count", TokenField::Output),
    ("prompt_token_count", TokenField::Input),
    ("total_token_count", TokenField::Total),
    ("total input tokens", TokenField::Input),
    ("total output tokens", TokenField::Output),
    ("completion_tokens", TokenField::Output),
    ("completion tokens", TokenField::Output),
    ("cache creation", TokenField::CacheWrite),
    ("cached_tokens", TokenField::CacheRead),
    ("prompt_tokens", TokenField::Input),
    ("prompt tokens", TokenField::Input),
    ("input_tokens", TokenField::Input),
    ("input tokens", TokenField::Input),
    ("output_tokens", TokenField::Output),
    ("output tokens", TokenField::Output),
    ("total_tokens", TokenField::Total),
    ("total tokens", TokenField::Total),
    ("tokens used", TokenField::Total),
    ("cache_read", TokenField::CacheRead),
    ("cache read", TokenField::CacheRead),
    ("cache_write", TokenField::CacheWrite),
    ("cache write", TokenField::CacheWrite),
    ("input", TokenField::Input),
    ("output", TokenField::Output),
];

fn extract_kv_tokens(orig: &str, lower: &str, out: &mut ExtractedMetrics) {
    let bytes = lower.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        // 仅在词边界起始处尝试匹配关键词
        if i > 0 && is_ident_char(bytes[i - 1]) {
            i += 1;
            continue;
        }

        let mut matched: Option<(usize, TokenField)> = None;
        for &(kw, field) in KV_TOKEN_PATTERNS {
            let kw_len = kw.len();
            if i + kw_len <= len && &bytes[i..i + kw_len] == kw.as_bytes() {
                let after = bytes.get(i + kw_len).copied();
                if after.is_none_or(|b| !is_ident_char(b)) {
                    matched = Some((kw_len, field));
                    break;
                }
            }
        }

        let Some((kw_len, field)) = matched else {
            i += 1;
            continue;
        };

        // 关键词之后必须是 `:`、`=` 或直接跟空白+数字
        let mut cursor = i + kw_len;
        while cursor < len && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        let had_sep = if cursor < len && (bytes[cursor] == b':' || bytes[cursor] == b'=') {
            cursor += 1;
            while cursor < len && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            true
        } else {
            false
        };

        // 对于裸词 `input` / `output` / `cache read` / `cache write`，要求必须显式带 `:` 或 `=`，避免误伤普通文本
        if !had_sep && matches!(kw_len, 5 | 6 | 10 | 11) {
            let raw_kw = &lower[i..i + kw_len];
            if matches!(raw_kw, "input" | "output" | "cache read" | "cache write") {
                i += kw_len;
                continue;
            }
        }

        if let Some((num, end_pos)) = read_number_token_at(orig, cursor) {
            match field {
                TokenField::Input => out.merge_max_input(num),
                TokenField::Output => out.merge_max_output(num),
                TokenField::CacheRead => out.merge_max_cache_read(num),
                TokenField::CacheWrite => out.merge_max_cache_write(num),
                TokenField::Total => out.merge_max_total(num),
            }
            i = end_pos;
        } else {
            i += kw_len;
        }
    }
}

/// 解析 `<number> <label>` 形式（例如 `4.5k sent`, `1.2k received`, `12.4k input`, `8.1k cache read`）
fn extract_prefix_tokens(orig: &str, lower: &str, out: &mut ExtractedMetrics) {
    let bytes = lower.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        // 数字必须位于词边界起始且不能紧接在 `$` 后
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        if i > 0 && (is_ident_char(bytes[i - 1]) || bytes[i - 1] == b'$' || bytes[i - 1] == b'.') {
            i += 1;
            continue;
        }

        let Some((num, num_end)) = read_number_token_at(orig, i) else {
            i += 1;
            continue;
        };

        let mut cursor = num_end;
        while cursor < len && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= len {
            break;
        }

        let rest = &lower[cursor..];
        let matched_field = if starts_with_word(rest, "sent") || starts_with_word(rest, "input") {
            Some((TokenField::Input, 5))
        } else if starts_with_word(rest, "received") {
            Some((TokenField::Output, 8))
        } else if starts_with_word(rest, "output") {
            Some((TokenField::Output, 6))
        } else if starts_with_word(rest, "cache read") {
            Some((TokenField::CacheRead, 10))
        } else if starts_with_word(rest, "cache write") {
            Some((TokenField::CacheWrite, 11))
        } else {
            None
        };

        if let Some((field, label_len)) = matched_field {
            // 若标签后紧跟 `:` / `=` 或 `tokens`（例如 `input_tokens=12400 output tokens: 3,200`），
            // 说明该词是下一个键值字段的 key，而非前面数字的单位标签。
            let after_label = lower[cursor + label_len..].trim_start();
            let is_next_kv_key = after_label.starts_with(':')
                || after_label.starts_with('=')
                || starts_with_word(after_label, "tokens")
                || starts_with_word(after_label, "token");
            if !is_next_kv_key {
                match field {
                    TokenField::Input => out.merge_max_input(num),
                    TokenField::Output => out.merge_max_output(num),
                    TokenField::CacheRead => out.merge_max_cache_read(num),
                    TokenField::CacheWrite => out.merge_max_cache_write(num),
                    TokenField::Total => out.merge_max_total(num),
                }
            }
            i = cursor + label_len;
        } else {
            i = num_end;
        }
    }
}

/// 提取行内显式美元金额（例如 `Total cost: $0.142`、`Cost: $0.03 message, $0.12 session`、`($0.142)`）
fn extract_usd_costs(orig: &str, lower: &str, out: &mut ExtractedMetrics) {
    // 1. 优先识别显式 `cost` / `cost_usd` / `total_cost_usd` 上下文
    let has_cost_kw = lower.contains("cost") || lower.contains("usd");
    let has_token_kw = out.input_tokens.is_some()
        || out.output_tokens.is_some()
        || out.cache_read_tokens.is_some()
        || out.total_tokens.is_some();

    // 查找所有 `$<float>` 片段
    let bytes = orig.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut dollar_amounts: Vec<(f64, bool)> = Vec::new();

    while i < len {
        if bytes[i] == b'$' {
            if let Some((amount, end_pos)) = read_usd_float_at(orig, i + 1) {
                let tail = lower[end_pos..].trim_start();
                let is_session = tail.starts_with("session") || tail.starts_with("total");
                dollar_amounts.push((amount, is_session));
                i = end_pos;
                continue;
            }
        }
        i += 1;
    }

    if !dollar_amounts.is_empty() && (has_cost_kw || has_token_kw) {
        if let Some((session_val, _)) = dollar_amounts.iter().find(|(_, is_sess)| *is_sess) {
            out.merge_max_cost(*session_val);
        } else {
            for (val, _) in dollar_amounts {
                out.merge_max_cost(val);
            }
        }
        return;
    }

    // 2. 兼容无 `$` 符号的 `total_cost_usd: 0.142` 或 `cost_usd=0.085`
    for key in ["total_cost_usd", "cost_usd"] {
        if let Some(pos) = lower.find(key) {
            let mut cursor = pos + key.len();
            while cursor < len && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < len && (bytes[cursor] == b':' || bytes[cursor] == b'=') {
                cursor += 1;
                while cursor < len && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                if cursor < len && bytes[cursor] == b'$' {
                    cursor += 1;
                }
                if let Some((val, _)) = read_usd_float_at(orig, cursor) {
                    out.merge_max_cost(val);
                }
            }
        }
    }
}

/// 递归从结构化 Hook / ACP JSON 中提取 Token 用量、成本和模型名称
fn extract_metrics_from_json(val: &Value, out: &mut ExtractedMetrics, depth: usize) {
    if depth > 6 {
        return;
    }
    let Some(obj) = val.as_object() else {
        return;
    };

    for (k, v) in obj {
        let kl = k.to_ascii_lowercase();
        if let Some(n) = json_value_to_u64(v) {
            match kl.as_str() {
                "input_tokens" | "inputtokens" | "prompt_tokens" | "prompttokens"
                | "prompt_token_count" | "prompttokencount" => out.merge_max_input(n),
                "output_tokens" | "outputtokens" | "completion_tokens" | "completiontokens"
                | "candidates_token_count" | "candidatestokencount" => out.merge_max_output(n),
                "cache_read_tokens" | "cachereadtokens" | "cache_read_input_tokens"
                | "cachereadinputtokens" | "cached_content_token_count"
                | "cachedcontenttokencount" | "cached_input_tokens" | "cached_tokens" => {
                    out.merge_max_cache_read(n)
                }
                "cache_write_tokens" | "cachewritetokens" | "cache_creation_input_tokens"
                | "cachecreationinputtokens" | "cache_creation_tokens" => {
                    out.merge_max_cache_write(n)
                }
                "total_tokens" | "totaltokens" | "total_token_count" | "totaltokencount"
                | "tokens_used" => out.merge_max_total(n),
                _ => {}
            }
        } else if let Some(f) = json_value_to_f64(v) {
            if matches!(
                kl.as_str(),
                "cost_usd" | "costusd" | "total_cost_usd" | "totalcostusd" | "estimated_cost_usd"
            ) {
                out.merge_max_cost(f);
            }
        } else if let Some(s) = v.as_str() {
            if matches!(kl.as_str(), "model" | "model_hint" | "modelname" | "model_name") {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    out.model_hint = Some(trimmed.to_string());
                }
            } else if matches!(kl.as_str(), "cost_usd" | "total_cost_usd") {
                if let Ok(f) = s.trim().trim_start_matches('$').parse::<f64>() {
                    out.merge_max_cost(f);
                }
            }
        } else if v.is_object() {
            extract_metrics_from_json(v, out, depth + 1);
        }
    }
}

fn json_value_to_u64(v: &Value) -> Option<u64> {
    if let Some(u) = v.as_u64() {
        return Some(u);
    }
    if let Some(i) = v.as_i64() {
        return (i >= 0).then_some(i as u64);
    }
    None
}

fn json_value_to_f64(v: &Value) -> Option<f64> {
    v.as_f64().filter(|f| f.is_finite() && *f >= 0.0)
}

fn read_number_token_at(s: &str, start: usize) -> Option<(u64, usize)> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    if start >= len || !bytes[start].is_ascii_digit() {
        return None;
    }

    let mut end = start;
    let mut dot_seen = false;
    while end < len {
        let b = bytes[end];
        if b.is_ascii_digit() || (b == b',' && bytes.get(end + 1).is_some_and(|n| n.is_ascii_digit())) {
            end += 1;
        } else if b == b'.' && !dot_seen && bytes.get(end + 1).is_some_and(|n| n.is_ascii_digit()) {
            dot_seen = true;
            end += 1;
        } else {
            break;
        }
    }
    // 消费可选单位后缀 k/K/m/M/b/B（后方不得紧接字母，避免把 12ms / 12mb 误认成百万）
    if end < len && matches!(bytes[end], b'k' | b'K' | b'm' | b'M' | b'b' | b'B') {
        let next = bytes.get(end + 1).copied();
        if next.is_none_or(|b| !b.is_ascii_alphabetic()) {
            end += 1;
        }
    }
    let slice = &s[start..end];
    let val = parse_human_number(slice)?;
    Some((val, end))
}

fn read_usd_float_at(s: &str, start: usize) -> Option<(f64, usize)> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    if start >= len || !bytes[start].is_ascii_digit() {
        return None;
    }
    let mut end = start;
    let mut dot_seen = false;
    while end < len {
        let b = bytes[end];
        if b.is_ascii_digit() || b == b',' {
            end += 1;
        } else if b == b'.' && !dot_seen {
            dot_seen = true;
            end += 1;
        } else {
            break;
        }
    }
    // 防止紧接字母（如 `$1abc`）
    if end < len && bytes[end].is_ascii_alphabetic() {
        return None;
    }
    let clean = s[start..end].trim_end_matches(['.', ',']).replace(',', "");
    let val: f64 = clean.parse().ok()?;
    if val.is_finite() && val >= 0.0 {
        Some((val, end))
    } else {
        None
    }
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn starts_with_word(haystack: &str, word: &str) -> bool {
    if !haystack.starts_with(word) {
        return false;
    }
    haystack
        .as_bytes()
        .get(word.len())
        .copied()
        .is_none_or(|b| !is_ident_char(b))
}

/// 从行内尝试识别模型标识提示
fn detect_model_hint(lower: &str) -> Option<String> {
    for tok in lower.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '.') {
        let clean = tok.trim_matches('.');
        if clean.len() < 4 {
            continue;
        }
        if clean.starts_with("claude-")
            || clean.starts_with("gpt-")
            || clean.starts_with("gemini-")
            || clean.starts_with("codex-")
            || clean == "o3"
            || clean.starts_with("o3-")
            || clean.starts_with("o4-")
        {
            return Some(clean.to_string());
        }
    }
    None
}

/// 内置模型单价表（每百万 Token 美元价格）：`(input, output, cache_read, cache_write)`
fn pricing_per_million(agent_kind: AgentKind, model_hint: Option<&str>) -> (f64, f64, f64, f64) {
    let hint = model_hint.unwrap_or("").to_ascii_lowercase();

    // 1. 若模型名称明确指明系列，优先按模型名称匹配
    if hint.contains("opus") {
        return (15.0, 75.0, 1.50, 18.75);
    }
    if hint.contains("haiku") {
        return (0.80, 4.00, 0.08, 1.00);
    }
    if hint.contains("claude") || hint.contains("sonnet") {
        return (3.00, 15.00, 0.30, 3.75);
    }
    if hint.contains("gemini") && hint.contains("flash") {
        return (0.15, 0.60, 0.0375, 0.0);
    }
    if hint.contains("gemini") {
        return (1.25, 5.00, 0.3125, 0.0);
    }
    if hint.contains("mini") && (hint.contains("gpt") || hint.contains("o4") || hint.contains("o3") || hint.contains("codex")) {
        return (1.10, 4.40, 0.275, 0.0);
    }
    if hint.contains("gpt") || hint.contains("codex") || hint.starts_with("o3") || hint.starts_with("o4") {
        return (2.00, 8.00, 0.50, 0.0);
    }

    // 2. 无明确模型提示时，按 AgentKind 默认单价表估算
    match agent_kind {
        AgentKind::Claude => (3.00, 15.00, 0.30, 3.75),
        AgentKind::Codex => (2.00, 8.00, 0.50, 0.0),
        AgentKind::Gemini => (1.25, 5.00, 0.3125, 0.0),
        // OpenCode / Aider / ACP / 通用默认
        _ => (3.00, 15.00, 0.30, 3.75),
    }
}

/// 根据 Token 数量与内置单价表估算美元成本（保留 6 位小数精度）
pub fn estimate_cost_usd(
    agent_kind: AgentKind,
    model_hint: Option<&str>,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
) -> f64 {
    let (p_in, p_out, p_cr, p_cw) = pricing_per_million(agent_kind, model_hint);
    let total = (input_tokens as f64) * p_in / 1_000_000.0
        + (output_tokens as f64) * p_out / 1_000_000.0
        + (cache_read_tokens as f64) * p_cr / 1_000_000.0
        + (cache_write_tokens as f64) * p_cw / 1_000_000.0;
    round_usd(total)
}

fn round_usd(usd: f64) -> f64 {
    (usd * 1_000_000.0).round() / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_strip_ansi_csi_osc_and_utf8() {
        let raw = "\x1b]0;Claude Code\x07\x1b[1;32mTotal cost:\x1b[0m \x1b[38;5;214m$0.142\x1b[0m 中文保留\n";
        assert_eq!(strip_ansi(raw), "Total cost: $0.142 中文保留\n");

        // 无 ESC 时原样返回
        assert_eq!(strip_ansi("plain text 12,450"), "plain text 12,450");

        // ST (\x1b\\) 结束的 OSC 序列
        let osc_st = "\x1b]9;通知标题\x1b\\input: 12.4k";
        assert_eq!(strip_ansi(osc_st), "input: 12.4k");
    }

    #[test]
    fn test_parse_human_number_variants() {
        assert_eq!(parse_human_number("12,450"), Some(12_450));
        assert_eq!(parse_human_number("12.4k"), Some(12_400));
        assert_eq!(parse_human_number("12.4K"), Some(12_400));
        assert_eq!(parse_human_number("1.2m"), Some(1_200_000));
        assert_eq!(parse_human_number("1,234.5k"), Some(1_234_500));
        assert_eq!(parse_human_number("5000"), Some(5_000));
        assert_eq!(parse_human_number("0"), Some(0));
        assert_eq!(parse_human_number("1.2.3"), None);
        assert_eq!(parse_human_number("abc"), None);
    }

    #[test]
    fn test_claude_code_ansi_colored_and_split_chunks() {
        let mut parser = SessionCostParser::new("sess-claude", "wt-1", AgentKind::Claude);

        // 分块跨 ANSI 与行边界投喂
        let chunk1 = b"\x1b[36minput: 12";
        let chunk2 = b".4k\x1b[0m, \x1b[33moutput: 3.2k\x1b[0m, cache read: 8.1k, cache write: 1.5k\r\n";
        assert!(parser.feed_pty_bytes(chunk1).is_none());
        let u1 = parser
            .feed_pty_bytes(chunk2)
            .expect("收到完整换行后应立即产出解析结果");
        assert_eq!(u1.input_tokens, 12_400);
        assert_eq!(u1.output_tokens, 3_200);
        assert_eq!(u1.cache_read_tokens, 8_100);
        assert_eq!(u1.cache_write_tokens, 1_500);
        assert_eq!(u1.source, CostSource::OutputParser);
        assert!(u1.estimated_cost_usd > 0.0);

        // 随后输出显式 Total cost
        let u2 = parser
            .feed_pty_bytes(b"\x1b[1;32mTotal cost: $0.142\x1b[0m\n")
            .expect("显式成本应更新账单");
        assert!((u2.estimated_cost_usd - 0.142).abs() < 1e-6);

        // 也测试下划线及逗号全量形式
        let mut parser2 = SessionCostParser::new("sess-c2", "wt-2", AgentKind::Claude);
        let u3 = parser2
            .feed_line("input_tokens=12400 output tokens: 3,200 cache_read_tokens: 8100 Cost: $0.085")
            .expect("应解析等号与全量格式");
        assert_eq!(u3.input_tokens, 12_400);
        assert_eq!(u3.output_tokens, 3_200);
        assert_eq!(u3.cache_read_tokens, 8_100);
        assert!((u3.estimated_cost_usd - 0.085).abs() < 1e-6);
    }

    #[test]
    fn test_codex_thousands_and_auto_pricing_estimation() {
        let mut parser = SessionCostParser::new("sess-codex", "wt-codex", AgentKind::Codex);

        // 仅输出 tokens used: 24,000（无显式 $ 金额）
        let u1 = parser
            .feed_line("\x1b[90mtokens used: 24,000\x1b[0m")
            .expect("应解析 Codex tokens used");
        assert_eq!(u1.input_tokens + u1.output_tokens, 24_000);
        assert!(u1.input_tokens > 0 && u1.output_tokens > 0);
        assert!(u1.estimated_cost_usd > 0.0, "无显式美元金额时应按单价表自动估算");
        assert_eq!(u1.source, CostSource::OutputParser);

        // 若之后给出精确 prompt_tokens / completion_tokens，则以精确拆分为准
        let u2 = parser
            .feed_line("prompt_tokens: 18,000, completion_tokens: 6,000, Total tokens: 24,000")
            .expect("显式 prompt/completion 应更新精确拆分");
        assert_eq!(u2.input_tokens, 18_000);
        assert_eq!(u2.output_tokens, 6_000);
        // Codex 单价: 18k * $2/1M + 6k * $8/1M = 0.036 + 0.048 = 0.084
        assert!((u2.estimated_cost_usd - 0.084).abs() < 1e-6);
    }

    #[test]
    fn test_aider_sent_received_cost_and_session_max() {
        let mut parser = SessionCostParser::new("sess-aider", "wt-aider", AgentKind::Aider);
        let u1 = parser
            .feed_line("Tokens: 4.5k sent, 1.2k received. Cost: $0.03")
            .expect("应解析 Aider sent/received/Cost");
        assert_eq!(u1.input_tokens, 4_500);
        assert_eq!(u1.output_tokens, 1_200);
        assert!((u1.estimated_cost_usd - 0.03).abs() < 1e-6);

        let u2 = parser
            .feed_line("Tokens: 9.0k sent, 2.5k received. Cost: $0.04 message, $0.12 session")
            .expect("应取 session 累计金额");
        assert_eq!(u2.input_tokens, 9_000);
        assert_eq!(u2.output_tokens, 2_500);
        assert!((u2.estimated_cost_usd - 0.12).abs() < 1e-6);
    }

    #[test]
    fn test_gemini_and_acp_structured_json_feeding() {
        // Gemini CLI 文本行（无显式 $ 金额）
        let mut gemini_parser = SessionCostParser::new("sess-gem", "wt-gem", AgentKind::Gemini);
        let ug = gemini_parser
            .feed_line("model: gemini-2.5-flash | prompt_token_count: 5000, candidates_token_count: 1200")
            .expect("应解析 Gemini CLI token 字段");
        assert_eq!(ug.input_tokens, 5_000);
        assert_eq!(ug.output_tokens, 1_200);
        assert_eq!(ug.model_hint.as_deref(), Some("gemini-2.5-flash"));
        // Flash 单价: 5000 * 0.15 / 1M + 1200 * 0.60 / 1M = 0.00075 + 0.00072 = 0.00147
        assert!((ug.estimated_cost_usd - 0.00147).abs() < 1e-6);

        // ACP 结构化 JSON 喂入
        let mut acp_parser = SessionCostParser::new("sess-acp", "wt-acp", AgentKind::Acp);
        let acp_msg = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "acp-1",
                "update": {
                    "sessionUpdate": "usage_update",
                    "model": "claude-opus-4-1",
                    "usage": {
                        "input_tokens": 10000,
                        "output_tokens": 2500,
                        "cache_read_tokens": 4000,
                        "cache_write_tokens": 500,
                        "total_cost_usd": 0.35
                    }
                }
            }
        });
        let ua = acp_parser
            .feed_structured_json(&acp_msg)
            .expect("应提取 ACP JSON 中的用量与费用");
        assert_eq!(ua.input_tokens, 10_000);
        assert_eq!(ua.output_tokens, 2_500);
        assert_eq!(ua.cache_read_tokens, 4_000);
        assert_eq!(ua.cache_write_tokens, 500);
        assert_eq!(ua.model_hint.as_deref(), Some("claude-opus-4-1"));
        assert_eq!(ua.source, CostSource::Acp);
        assert!((ua.estimated_cost_usd - 0.35).abs() < 1e-6);
    }

    #[test]
    fn test_duplicate_cumulative_lines_never_double_count() {
        let mut parser = SessionCostParser::new("sess-dup", "wt-dup", AgentKind::Claude);

        let first = parser
            .feed_line("input: 12.4k, output: 3.2k, cache read: 8.1k, Total cost: $0.142")
            .expect("首次打印应触发更新");
        assert_eq!(first.input_tokens, 12_400);
        assert_eq!(first.output_tokens, 3_200);
        assert_eq!(first.cache_read_tokens, 8_100);
        assert!((first.estimated_cost_usd - 0.142).abs() < 1e-6);

        // 重复打印完全相同的累计行 -> 不得累加翻倍，且不再触发无效变更事件
        assert!(parser
            .feed_line("input: 12.4k, output: 3.2k, cache read: 8.1k, Total cost: $0.142")
            .is_none());
        assert!(parser
            .feed_line("input: 12.4k, output: 3.2k, cache read: 8.1k, Total cost: $0.142")
            .is_none());
        assert_eq!(parser.usage().input_tokens, 12_400);
        assert_eq!(parser.usage().output_tokens, 3_200);
        assert!((parser.usage().estimated_cost_usd - 0.142).abs() < 1e-6);

        // 打印更小的旧快照行 -> 同样单调取最大值，绝不回退
        assert!(parser
            .feed_line("input: 5.0k, output: 1.0k, Total cost: $0.05")
            .is_none());
        assert_eq!(parser.usage().input_tokens, 12_400);

        // 打印更大的新累计行 -> 单调更新到新最大值
        let grown = parser
            .feed_line("input: 20.0k, output: 4.0k, Total cost: $0.210")
            .expect("累计增长应触发更新");
        assert_eq!(grown.input_tokens, 20_000);
        assert_eq!(grown.output_tokens, 4_000);
        assert!((grown.estimated_cost_usd - 0.210).abs() < 1e-6);
    }

    #[test]
    fn test_unrelated_output_has_no_false_positives() {
        let mut parser = SessionCostParser::new("sess-noise", "wt-noise", AgentKind::Claude);
        assert!(parser
            .feed_line("running 12 tests, duration: 12ms, throughput: 500, memory: 24mb")
            .is_none());
        assert!(parser
            .feed_line("fn handle_input(input: u64) -> u64 { input + 1 }")
            .is_none());
        assert!(!parser.has_data());
    }
}
