//! Editing the file shown in the Live view: "Edit" swaps the code view for a plain text editor holding the
//! whole file; Save writes it back (temp file + rename, line endings kept), Cancel drops the changes. While
//! the editor is open the view is frozen (agent reads/edits only move the trail), so nothing is lost under
//! the user's cursor.
//!
//! 新功能：Live 组件里的代码可以直接编辑并保存（用户要求，效果像简易代码编辑器）。

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use slint::{ComponentHandle, SharedString};

use super::{render, AppWindow, LiveUi, STATE};

/// Larger files open read-only (a plain text editor gets slow well before the 4 MB view limit).
const MAX_EDIT_BYTES: u64 = 1024 * 1024;

struct Edit {
    path: PathBuf,
    /// The file as it was when the editor opened (to spot a change on disk before saving).
    original: String,
    crlf: bool,
    /// The user saw the "changed on disk" warning: the next Save overwrites.
    overwrite: bool,
}

thread_local! {
    static EDIT: RefCell<Option<Edit>> = const { RefCell::new(None) };
}

/// True while the editor is open (the view does not re-render under it).
pub(super) fn active() -> bool {
    EDIT.with(|e| e.borrow().is_some())
}

/// The file can be opened in the editor: a text file on disk, not too large, not a credentials file.
pub(super) fn editable(path: &Path) -> bool {
    !harness_settings::fsx::is_forbidden(path)
        && std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_EDIT_BYTES)
}

pub(super) fn wire(window: &AppWindow) {
    let ui = window.global::<LiveUi>();
    let weak = window.as_weak();
    ui.on_edit_start(move || {
        if let Some(window) = weak.upgrade() {
            start(&window);
        }
    });
    let weak = window.as_weak();
    ui.on_edit_changed(move |text| {
        if let Some(window) = weak.upgrade() {
            changed(&window, &text);
        }
    });
    let weak = window.as_weak();
    ui.on_edit_save(move |text| {
        if let Some(window) = weak.upgrade() {
            save(&window, &text);
        }
    });
    let weak = window.as_weak();
    ui.on_edit_cancel(move || {
        if let Some(window) = weak.upgrade() {
            close(&window);
        }
    });
}

fn start(window: &AppWindow) {
    let Some(path) = STATE.with(|s| s.borrow().shown.as_ref().map(|t| t.path.clone())) else {
        return;
    };
    let ui = window.global::<LiveUi>();
    if !editable(&path) {
        ui.set_note("This file cannot be edited here.".into());
        return;
    }
    let Ok(Ok(text)) = std::fs::read(&path).map(String::from_utf8) else {
        ui.set_note("Not a UTF-8 text file: it stays read-only.".into());
        return;
    };
    let crlf = text.contains("\r\n");
    let shown = text.replace("\r\n", "\n");
    EDIT.with(|e| {
        *e.borrow_mut() = Some(Edit {
            path,
            original: text,
            crlf,
            overwrite: false,
        });
    });
    // 编辑时暂停跟随，agent 的读写不会把视图挪走。
    ui.set_follow(false);
    ui.set_edit_lines(line_count(&shown));
    ui.set_edit_text(shown.into());
    ui.set_edit_dirty(false);
    ui.set_edit_note(SharedString::new());
    ui.set_editing(true);
}

fn changed(window: &AppWindow, text: &str) {
    let dirty = EDIT.with(|e| {
        e.borrow()
            .as_ref()
            .is_some_and(|e| e.original.replace("\r\n", "\n") != text)
    });
    let ui = window.global::<LiveUi>();
    ui.set_edit_lines(line_count(text));
    ui.set_edit_dirty(dirty);
}

fn save(window: &AppWindow, text: &str) {
    let ui = window.global::<LiveUi>();
    let Some((path, original, crlf, overwrite)) = EDIT.with(|e| {
        e.borrow()
            .as_ref()
            .map(|e| (e.path.clone(), e.original.clone(), e.crlf, e.overwrite))
    }) else {
        return;
    };
    let on_disk = std::fs::read(&path)
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    if on_disk.as_deref() != Some(original.as_str()) && !overwrite {
        EDIT.with(|e| {
            if let Some(e) = e.borrow_mut().as_mut() {
                e.overwrite = true;
            }
        });
        ui.set_edit_note("Changed on disk since you opened it: Save again to overwrite.".into());
        return;
    }
    let body = if crlf {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text.to_owned()
    };
    match write_atomic(&path, body.as_bytes()) {
        Ok(()) => close(window),
        Err(err) => ui.set_edit_note(format!("Could not save: {err}").into()),
    }
}

/// Leaves the editor and shows the file again (as saved, or unchanged on Cancel).
fn close(window: &AppWindow) {
    EDIT.with(|e| e.borrow_mut().take());
    let ui = window.global::<LiveUi>();
    ui.set_editing(false);
    ui.set_edit_dirty(false);
    ui.set_edit_note(SharedString::new());
    ui.set_edit_text(SharedString::new());
    let shown = STATE.with(|s| s.borrow().shown.clone());
    render(window, shown.as_ref());
}

/// Temp file in the same directory, then rename over the original (a crash never leaves half a file).
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path
        .file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
    let tmp = path.with_file_name(format!(".{name}.harness-edit-{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn line_count(text: &str) -> i32 {
    i32::try_from(text.split('\n').count()).unwrap_or(i32::MAX)
}
