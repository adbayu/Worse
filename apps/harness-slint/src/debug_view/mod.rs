//! Settings › Debug viewer: reads the hub's debug log (`harness_agent_hub::debug_log`, `<home>/logs/debug.jsonl`)
//! and shows each record (prompts with Harness's injected context, setup, usage) in `DebugUi`.

use std::cell::RefCell;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use serde_json::Value;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::ui::{AppWindow, DebugRow, DebugUi};

mod format;

/// Only the end of a large log is read.
const TAIL_BYTES: u64 = 8 * 1024 * 1024;
/// Newest records shown.
const MAX_RECORDS: usize = 400;

#[derive(Default)]
struct State {
    window: Option<slint::Weak<AppWindow>>,
    /// Shown records, newest first, after the filter.
    shown: Vec<Value>,
    filter: String,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn install(window: &AppWindow) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.window = Some(window.as_weak());
        s.filter = "all".into();
    });
    let ui = window.global::<DebugUi>();
    ui.on_refresh(refresh);
    ui.on_select(select);
    ui.on_set_filter(|filter| {
        STATE.with(|s| s.borrow_mut().filter = filter.to_string());
        with_ui(|ui| ui.set_filter(filter));
        refresh();
    });
    ui.on_reveal(reveal);
    ui.on_clear(clear);
}

fn with_ui(f: impl FnOnce(&DebugUi)) {
    let window = STATE.with(|s| s.borrow().window.as_ref().and_then(slint::Weak::upgrade));
    if let Some(window) = window {
        f(&window.global::<DebugUi>());
    }
}

fn files() -> Vec<PathBuf> {
    [
        harness_agent_hub::debug_log::rotated_file(),
        harness_agent_hub::debug_log::file(),
    ]
    .into_iter()
    .flatten()
    .filter(|p| p.exists())
    .collect()
}

/// Last `TAIL_BYTES` of a file, starting at a whole line.
fn tail(path: &PathBuf) -> String {
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map_or(0, |m| m.len());
    let start = len.saturating_sub(TAIL_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    let _ = file.read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if start > 0 {
        text.split_once('\n')
            .map(|(_, rest)| rest.to_owned())
            .unwrap_or_default()
    } else {
        text
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn refresh() {
    let mut records: Vec<Value> = Vec::new();
    for path in files() {
        records.extend(
            tail(&path)
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok()),
        );
    }
    if records.len() > MAX_RECORDS {
        records.drain(..records.len() - MAX_RECORDS);
    }
    let summary = format::summary(&records);
    let filter = STATE.with(|s| s.borrow().filter.clone());
    let now = now_ms();
    let shown: Vec<Value> = records
        .into_iter()
        .rev()
        .filter(|r| format::matches(r, &filter))
        .collect();
    let rows: Vec<DebugRow> = shown
        .iter()
        .map(|r| {
            let (title, size, warn) = format::row_text(r);
            DebugRow {
                time: format::age(r.get("ts").and_then(Value::as_u64).unwrap_or(0), now).into(),
                kind: format::kind_of(r).into(),
                agent: r.get("agent").and_then(Value::as_str).unwrap_or("").into(),
                title: title.into(),
                size: size.into(),
                warn,
            }
        })
        .collect();
    STATE.with(|s| s.borrow_mut().shown = shown);
    let enabled = harness_agent_hub::debug_log::enabled();
    let path = harness_agent_hub::debug_log::file()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    with_ui(|ui| {
        ui.set_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_selected(-1);
        ui.set_detail(SharedString::new());
        ui.set_summary(summary.into());
        ui.set_path(path.into());
        ui.set_status(if enabled {
            SharedString::new()
        } else {
            "Debug mode is off: nothing new is recorded.".into()
        });
    });
}

fn select(index: i32) {
    let detail = STATE.with(|s| {
        usize::try_from(index)
            .ok()
            .and_then(|i| s.borrow().shown.get(i).map(format::detail))
    });
    if let Some(detail) = detail {
        with_ui(|ui| {
            ui.set_selected(index);
            ui.set_detail(detail.into());
        });
    }
}

fn reveal() {
    use harness_platform::PathRevealer;
    let Some(path) = harness_agent_hub::debug_log::file() else {
        return;
    };
    // 日志还不存在时打开所在目录，而不是什么都不做。
    let target = if path.exists() {
        path
    } else {
        match path.parent() {
            Some(dir) => {
                let _ = std::fs::create_dir_all(dir);
                dir.to_path_buf()
            }
            None => return,
        }
    };
    let _ = harness_platform::desktop::SystemPathRevealer::new().reveal(&target);
}

fn clear() {
    for path in files() {
        let _ = std::fs::remove_file(path);
    }
    refresh();
    with_ui(|ui| ui.set_status("Debug log cleared.".into()));
}
