//! Pure formatting of debug records (`harness_agent_hub::debug_log` lines) into rows, details and a summary.

use std::fmt::Write as _;

use serde_json::Value;

/// A prompt above this many estimated tokens is flagged in the list.
const WARN_TOKENS: u64 = 20_000;

pub(super) fn kind_of(record: &Value) -> &'static str {
    let kind = record.get("kind").and_then(Value::as_str).unwrap_or("");
    let method = record.get("method").and_then(Value::as_str).unwrap_or("");
    match (kind, method) {
        ("send", "session/prompt") => "prompt",
        ("send", "session/new" | "session/load" | "initialize") | ("spawn", _) => "setup",
        ("result", _) | ("update", "usage_update") => "usage",
        ("update", _) => "update",
        _ => "send",
    }
}

pub(super) fn matches(record: &Value, filter: &str) -> bool {
    match filter {
        "prompt" | "usage" | "setup" => kind_of(record) == filter,
        _ => true,
    }
}

fn str_of<'a>(record: &'a Value, key: &str) -> &'a str {
    record.get(key).and_then(Value::as_str).unwrap_or("")
}

fn num(record: &Value, key: &str) -> u64 {
    record.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// `52.3k` style count.
pub(super) fn short(n: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let f = n as f64;
    if n >= 1_000_000 {
        format!("{:.1}M", f / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", f / 1_000.0)
    } else {
        n.to_string()
    }
}

/// "12s ago" from a record timestamp (ms) and now (ms).
pub(super) fn age(ts: u64, now: u64) -> String {
    let secs = now.saturating_sub(ts) / 1000;
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m", secs / 60),
        3600..=86_399 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86_400),
    }
}

fn blocks(record: &Value) -> Vec<&Value> {
    record
        .get("blocks")
        .and_then(Value::as_array)
        .map(|b| b.iter().collect())
        .unwrap_or_default()
}

/// Chars per block label, largest first (labels repeat, e.g. several context files).
fn by_label(record: &Value) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = Vec::new();
    for block in blocks(record) {
        let label = str_of(block, "label").to_owned();
        let chars = num(block, "chars");
        match out.iter_mut().find(|(l, _)| *l == label) {
            Some(entry) => entry.1 += chars,
            None => out.push((label, chars)),
        }
    }
    out.sort_by_key(|(_, chars)| std::cmp::Reverse(*chars));
    out
}

/// Numeric fields of a usage object, `inputTokens 1200 · cachedReadTokens 50k`.
fn usage_line(usage: &Value) -> String {
    let Some(map) = usage.as_object() else {
        return String::new();
    };
    map.iter()
        .filter_map(|(k, v)| {
            v.as_u64()
                .map(|n| format!("{k} {}", short(n)))
                .or_else(|| v.as_f64().map(|f| format!("{k} {f:.4}")))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// (title, size, warn) of a row.
pub(super) fn row_text(record: &Value) -> (String, String, bool) {
    match kind_of(record) {
        "prompt" => {
            let tokens = num(record, "approxTokens");
            let top: Vec<String> = by_label(record)
                .into_iter()
                .take(4)
                .map(|(l, c)| format!("{l} {}", short(c)))
                .collect();
            let session = str_of(record, "session");
            let title = format!(
                "{} blocks · {}{}",
                blocks(record).len(),
                top.join(" · "),
                if session.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", session.get(..8).unwrap_or(session))
                }
            );
            let size = format!(
                "{} chars ~{} tok",
                short(num(record, "chars")),
                short(tokens)
            );
            (title, size, tokens > WARN_TOKENS)
        }
        "usage" => {
            let usage = record
                .pointer("/result/usage")
                .or_else(|| record.get("update"))
                .cloned()
                .unwrap_or(Value::Null);
            let stop = record
                .pointer("/result/stopReason")
                .and_then(Value::as_str)
                .map(|s| format!("stop {s} · "))
                .unwrap_or_default();
            (
                format!("{stop}{}", usage_line(&usage)),
                String::new(),
                false,
            )
        }
        "setup" if str_of(record, "kind") == "spawn" => {
            let args = record
                .get("args")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            (
                format!("launch {} {args}", str_of(record, "program")),
                String::new(),
                false,
            )
        }
        "setup" => {
            let servers = record
                .pointer("/params/mcpServers")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|s| s.get("name").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let title = if servers.is_empty() {
                str_of(record, "method").to_owned()
            } else {
                format!(
                    "{} · {} MCP servers: {}",
                    str_of(record, "method"),
                    servers.len(),
                    servers.join(", ")
                )
            };
            let size = short(u64::try_from(record.to_string().len()).unwrap_or(0));
            (title, size, false)
        }
        "update" => (
            format!("update {}", str_of(record, "method")),
            String::new(),
            false,
        ),
        _ => (str_of(record, "method").to_owned(), String::new(), false),
    }
}

/// Full text of a record: a prompt as labelled blocks, anything else as pretty JSON.
pub(super) fn detail(record: &Value) -> String {
    if kind_of(record) != "prompt" {
        return serde_json::to_string_pretty(record).unwrap_or_default();
    }
    let mut out = format!(
        "PROMPT to {} · session {} · {} chars (~{} tokens)\n",
        str_of(record, "agent"),
        str_of(record, "session"),
        num(record, "chars"),
        num(record, "approxTokens"),
    );
    out.push_str("Size by part: ");
    let parts: Vec<String> = by_label(record)
        .into_iter()
        .map(|(l, c)| format!("{l} {}", short(c)))
        .collect();
    out.push_str(&parts.join(" · "));
    out.push('\n');
    for (i, block) in blocks(record).into_iter().enumerate() {
        let chars = num(block, "chars");
        let _ = write!(
            out,
            "\n──── [{}] {} · {} chars (~{} tokens) ────\n{}\n",
            i + 1,
            str_of(block, "label"),
            chars,
            chars / 4,
            str_of(block, "text"),
        );
    }
    out
}

/// One-paragraph summary: the latest prompt's size by part and the latest usage report.
pub(super) fn summary(records: &[Value]) -> String {
    let prompts = records.iter().filter(|r| kind_of(r) == "prompt").count();
    let mut out = format!("{} records · {prompts} prompts", records.len());
    if let Some(last) = records.iter().rev().find(|r| kind_of(r) == "prompt") {
        let parts: Vec<String> = by_label(last)
            .into_iter()
            .take(6)
            .map(|(l, c)| format!("{l} {}", short(c / 4)))
            .collect();
        let _ = write!(
            out,
            "\nLatest prompt ({}): ~{} tokens = {}",
            str_of(last, "agent"),
            short(num(last, "approxTokens")),
            parts.join(" + "),
        );
    }
    if let Some(last) = records.iter().rev().find(|r| kind_of(r) == "usage") {
        let _ = write!(out, "\nLatest usage: {}", row_text(last).0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prompt_rows_sum_labels_and_flag_large_prompts() {
        let record = json!({"kind": "send", "method": "session/prompt", "agent": "claude-code",
        "session": "abcdef123456", "chars": 100_000, "approxTokens": 25_000, "blocks": [
            {"label": "harness-memory", "chars": 60_000, "text": "m"},
            {"label": "harness-recall", "chars": 39_000, "text": "r"},
            {"label": "user", "chars": 1_000, "text": "hi"},
        ]});
        assert_eq!(kind_of(&record), "prompt");
        let (title, size, warn) = row_text(&record);
        assert!(
            title.starts_with("3 blocks · harness-memory 60.0k"),
            "{title}"
        );
        assert!(title.ends_with("abcdef12"));
        assert_eq!(size, "100.0k chars ~25.0k tok");
        assert!(warn);
        assert!(detail(&record).contains("[2] harness-recall · 39000 chars"));
        assert!(summary(&[record]).contains("~25.0k tokens = harness-memory 15.0k"));
    }

    #[test]
    fn usage_and_setup_rows() {
        let usage = json!({"kind": "result", "result": {"stopReason": "end_turn",
            "usage": {"inputTokens": 1200, "cachedReadTokens": 50_000}}});
        assert_eq!(kind_of(&usage), "usage");
        assert_eq!(
            row_text(&usage).0,
            "stop end_turn · cachedReadTokens 50.0k · inputTokens 1.2k"
        );
        let new = json!({"kind": "send", "method": "session/new",
            "params": {"mcpServers": [{"name": "harness-memory"}, {"name": "x"}]}});
        assert!(matches(&new, "setup") && !matches(&new, "prompt"));
        assert!(row_text(&new)
            .0
            .contains("2 MCP servers: harness-memory, x"));
        assert_eq!(age(1_000, 61_000), "1m");
    }
}
