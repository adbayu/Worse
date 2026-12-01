//! Debug mode (Settings › Debug): records what Harness sends to agent CLIs and what they report back, so a
//! user can see every prompt with the context Harness injected (memory, recall, hand-over, hints), the
//! session setup (MCP servers, `_meta`), process launches and token usage. Off by default; nothing is
//! written while off. Lines go to `<home>/logs/debug.jsonl` (rotated to `debug.1.jsonl` at 32 MB).
//!
//! Secrets never reach the file: values under keys such as `env`, `headers`, `authorization`, `apiKey`,
//! `token`, `secret` or `password` are replaced with `[redacted]`.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex};

use serde_json::{json, Value};

static ENABLED: AtomicBool = AtomicBool::new(false);
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static WRITER: Mutex<Option<mpsc::Sender<(PathBuf, String)>>> = Mutex::new(None);
/// pid → agent id, and native ACP session id → Harness session id, so records name what they belong to.
static NAMES: Mutex<Option<Names>> = Mutex::new(None);

#[derive(Default)]
struct Names {
    pids: HashMap<u32, String>,
    sessions: HashMap<String, String>,
}

const FILE: &str = "debug.jsonl";
const ROTATED: &str = "debug.1.jsonl";
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Longest string kept in one record (a prompt block, a tool input).
const MAX_STRING: usize = 200_000;
const SECRET_KEYS: &[&str] = &[
    "env",
    "headers",
    "authorization",
    "apikey",
    "api_key",
    "token",
    "accesstoken",
    "refreshtoken",
    "secret",
    "clientsecret",
    "password",
    "cookie",
];
/// Streaming updates that would flood the file; their text is already in the transcript.
const NOISY_UPDATES: &[&str] = &[
    "agent_message_chunk",
    "agent_thought_chunk",
    "user_message_chunk",
    "tool_call_update",
];

/// Turns debug mode on or off (Settings › Debug mode).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

#[must_use]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Directory of the debug file: `<home>/logs`. Set by `Hub::start`.
pub fn set_dir(dir: PathBuf) {
    if let Ok(mut slot) = DIR.lock() {
        *slot = Some(dir);
    }
}

/// Path of the current debug file, once the hub started.
#[must_use]
pub fn file() -> Option<PathBuf> {
    DIR.lock().ok()?.as_ref().map(|d| d.join(FILE))
}

/// Path of the previous (rotated) debug file.
#[must_use]
pub fn rotated_file() -> Option<PathBuf> {
    DIR.lock().ok()?.as_ref().map(|d| d.join(ROTATED))
}

fn with_names<R>(f: impl FnOnce(&mut Names) -> R) -> Option<R> {
    let mut slot = NAMES.lock().ok()?;
    Some(f(slot.get_or_insert_with(Names::default)))
}

/// Records a launched agent process (program, args, env variable names only).
pub(crate) fn spawned(
    agent: &str,
    pid: Option<u32>,
    program: &str,
    args: &[String],
    env: &[String],
) {
    if let Some(pid) = pid {
        with_names(|n| n.pids.insert(pid, agent.to_owned()));
    }
    if !enabled() {
        return;
    }
    write(json!({
        "kind": "spawn",
        "agent": agent,
        "pid": pid,
        "program": program,
        "args": args,
        "envNames": env,
    }));
}

/// Links an ACP session id to the Harness session it serves.
pub(crate) fn name_session(native: &str, session: &str) {
    with_names(|n| n.sessions.insert(native.to_owned(), session.to_owned()));
}

/// An outgoing request or notification to an agent.
pub(crate) fn outgoing(pid: Option<u32>, method: &str, params: &Value) {
    if !enabled() {
        return;
    }
    let mut record = base("send", pid, method, params);
    if method == "session/prompt" {
        let blocks = prompt_blocks(params);
        let chars: usize = blocks
            .iter()
            .filter_map(|b| b.get("chars").and_then(Value::as_u64))
            .map(|n| usize::try_from(n).unwrap_or(0))
            .sum();
        record["chars"] = json!(chars);
        record["approxTokens"] = json!(chars / 4);
        record["blocks"] = Value::Array(blocks);
    } else {
        record["params"] = redact(params);
    }
    write(record);
}

/// A response of an agent; kept only when it reports usage or a stop reason (the end of a prompt).
pub(crate) fn response(pid: Option<u32>, result: &Value) {
    if !enabled() || !(result.get("usage").is_some() || result.get("stopReason").is_some()) {
        return;
    }
    let mut record = base("result", pid, "", &Value::Null);
    record["result"] = redact(result);
    write(record);
}

/// An inbound `session/update` (usage, plan, mode changes, tool calls); streaming chunks are skipped.
pub(crate) fn update(pid: Option<u32>, native: &str, update: &Value) {
    if !enabled() {
        return;
    }
    let kind = update
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .unwrap_or("");
    if NOISY_UPDATES.contains(&kind) {
        return;
    }
    let mut record = base("update", pid, kind, &json!({ "sessionId": native }));
    record["update"] = redact(update);
    write(record);
}

fn base(kind: &str, pid: Option<u32>, method: &str, params: &Value) -> Value {
    let native = params
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let (agent, session) = with_names(|n| {
        (
            pid.and_then(|p| n.pids.get(&p).cloned()),
            n.sessions.get(native).cloned(),
        )
    })
    .unwrap_or_default();
    json!({
        "kind": kind,
        "method": method,
        "agent": agent.unwrap_or_default(),
        "pid": pid,
        "native": native,
        "session": session.unwrap_or_default(),
    })
}

/// One entry per prompt block: its label (the leading `<tag>`, `user` for the last text), size and text.
fn prompt_blocks(params: &Value) -> Vec<Value> {
    let list = params
        .get("prompt")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let last_text = list
        .iter()
        .rposition(|b| b.get("type").and_then(Value::as_str) == Some("text"));
    list.iter()
        .enumerate()
        .map(|(i, block)| {
            let kind = block.get("type").and_then(Value::as_str).unwrap_or("?");
            let text = match kind {
                "text" => block.get("text").and_then(Value::as_str).unwrap_or(""),
                "resource" => block
                    .pointer("/resource/text")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                _ => "",
            };
            let label = if Some(i) == last_text {
                "user".to_owned()
            } else if kind == "text" {
                label_of(text)
            } else {
                kind.to_owned()
            };
            let shown = if kind == "image" {
                "[image]".to_owned()
            } else {
                truncate(text)
            };
            json!({ "label": label, "type": kind, "chars": text.len(), "text": shown })
        })
        .collect()
}

/// The first tag name of a block (`<harness-memory scope=…>` → `harness-memory`), else `text`.
fn label_of(text: &str) -> String {
    let trimmed = text.trim_start();
    let Some(rest) = trimmed.strip_prefix('<') else {
        return "text".into();
    };
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if name.is_empty() {
        "text".into()
    } else {
        name
    }
}

fn truncate(text: &str) -> String {
    if text.len() <= MAX_STRING {
        return text.to_owned();
    }
    let mut end = MAX_STRING;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… [{} more bytes]", &text[..end], text.len() - end)
}

/// Copy of `value` with secret-looking keys blanked and long strings cut.
#[must_use]
pub fn redact(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| {
                    let key = k.to_ascii_lowercase();
                    let secret = SECRET_KEYS.contains(&key.as_str());
                    let v = if secret && !v.is_null() {
                        Value::from("[redacted]")
                    } else {
                        redact(v)
                    };
                    (k.clone(), v)
                })
                .collect(),
        ),
        Value::Array(list) => Value::Array(list.iter().map(redact).collect()),
        Value::String(s) if s.len() > MAX_STRING => Value::from(truncate(s)),
        other => other.clone(),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn write(mut record: Value) {
    let Some(path) = file() else {
        return;
    };
    record["ts"] = json!(now_ms());
    let line = record.to_string();
    let Ok(mut slot) = WRITER.lock() else {
        return;
    };
    let sender = slot.get_or_insert_with(spawn_writer);
    if sender.send((path.clone(), line.clone())).is_err() {
        // 写线程退出（例如 panic）后重新启动，避免调试日志从此静默丢失。
        let fresh = spawn_writer();
        let _ = fresh.send((path, line));
        *slot = Some(fresh);
    }
}

/// One background thread appends lines, so agent I/O never waits on the disk.
fn spawn_writer() -> mpsc::Sender<(PathBuf, String)> {
    let (tx, rx) = mpsc::channel::<(PathBuf, String)>();
    let _ = std::thread::Builder::new()
        .name("harness-debug-log".into())
        .spawn(move || {
            while let Ok((path, line)) = rx.recv() {
                append(&path, &line);
            }
        });
    tx
}

fn append(path: &std::path::Path, line: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_FILE_BYTES) {
        let _ = std::fs::rename(path, path.with_file_name(ROTATED));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets_and_labels_blocks() {
        let params = json!({"mcpServers": [{"name": "x", "env": [{"name": "KEY", "value": "s3cret"}],
            "headers": [{"name": "Authorization", "value": "Bearer t"}]}], "apiKey": "k"});
        let out = redact(&params).to_string();
        assert!(!out.contains("s3cret") && !out.contains("Bearer t") && !out.contains("\"k\""));
        assert!(out.contains("\"name\":\"x\""));

        let prompt = json!({"prompt": [
            {"type": "text", "text": "<harness-memory scope=\"project\">m</harness-memory>"},
            {"type": "text", "text": "plain"},
            {"type": "image", "data": "AAAA"},
            {"type": "text", "text": "hello"},
        ]});
        let blocks = prompt_blocks(&prompt);
        let labels: Vec<&str> = blocks
            .iter()
            .filter_map(|b| b.get("label").and_then(Value::as_str))
            .collect();
        assert_eq!(labels, ["harness-memory", "text", "image", "user"]);
        assert_eq!(
            blocks[2].get("text").and_then(Value::as_str),
            Some("[image]")
        );
    }
}
