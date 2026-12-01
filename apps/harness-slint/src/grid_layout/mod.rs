//! Widget grid (`ui/layout/grid_ui.slint`): the "ide" / "studio" / "code" snap layouts and the user's own
//! "grid" arrangement show the window as a 12×12 grid of widgets. This module owns the placement, rejects
//! drops on taken spots and saves edits as the "grid" arrangement (`appearance.gridLayout`). Extra chat
//! widgets pinned to sessions live in `chats.rs` / `slots.rs`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use serde_json::Value;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::ui::{AppWindow, GridCell, GridUi, LiveUi, Look, PeekView};

mod attach;
mod chats;
mod layout;
mod slots;
mod usage;

pub use attach::{attach_context, attach_to_pane};
pub use chats::{panes_changed, peek, session_opened, sessions_changed, slot_of};
use layout::Cell;

const TAKEN: &str = "That spot is taken: the widget went back.";
const FULL: &str = "No room left on the grid: close or shrink a widget first.";

#[derive(Default)]
struct State {
    window: Option<slint::Weak<AppWindow>>,
    arrangement: String,
    saved: String,
    cells: Vec<Cell>,
    /// Session open in the main chat.
    active: Option<String>,
    /// Session titles (sidebar order events and peeks).
    titles: HashMap<String, String>,
    /// Latest tail of each pinned session.
    glances: HashMap<String, chats::Glance>,
    /// Peek refresh ticks (idle sessions are refreshed less often).
    tick: u32,
    /// Files attached to each extra chat's next message (`attach.rs`).
    files: HashMap<String, Vec<std::path::PathBuf>>,
    /// Sessions and skills picked from an extra chat's "@" popup: (chip label, context item), after the files.
    extras: HashMap<String, Vec<(String, harness_core_api::ContextItem)>>,
    widgets: Rc<VecModel<GridCell>>,
    peeks: Rc<VecModel<PeekView>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn is_grid(arrangement: &str) -> bool {
    layout::GRID_ARRANGEMENTS.contains(&arrangement)
}

pub fn install(window: &AppWindow) {
    let ui = window.global::<GridUi>();
    STATE.with(|s| {
        let s = s.borrow();
        ui.set_widgets(ModelRc::from(s.widgets.clone()));
        ui.set_peeks(ModelRc::from(s.peeks.clone()));
    });
    STATE.with(|s| s.borrow_mut().window = Some(window.as_weak()));
    ui.on_moved(|id, col, row| {
        edit(|cells| layout::move_to(cells, &id, col, row), TAKEN);
    });
    ui.on_resized(|id, col, row, w, h| {
        edit(|cells| layout::resize(cells, &id, (col, row), w, h), TAKEN);
    });
    ui.on_close(|id| {
        edit(
            |cells| {
                layout::close(cells, &id);
                true
            },
            "",
        );
        // 修复：关掉钉着会话的聊天组件后，侧栏行上的颜色标记也要去掉。
        if slots::number(&id) > 1 {
            crate::bridge::refresh_session_rows();
        }
    });
    ui.on_add(|id| edit(|cells| layout::add(cells, &id), FULL));
    ui.on_reset(|| {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.cells = layout::for_arrangement("grid", "");
        });
        save();
        push(true);
        crate::bridge::refresh_session_rows();
    });
    chats::wire(&ui);
    attach::wire(&ui);
    push(true);
}

/// Settings snapshot → grid (from `settings::state::apply_layout`). Only re-places widgets when the
/// arrangement or the saved layout changed, so an unrelated settings write does not undo a drag in flight.
pub fn apply(arrangement: &str, saved: &str) {
    let changed = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.arrangement == arrangement && s.saved == saved && !s.cells.is_empty() {
            return false;
        }
        arrangement.clone_into(&mut s.arrangement);
        saved.clone_into(&mut s.saved);
        s.cells = layout::for_arrangement(arrangement, saved);
        true
    });
    if changed {
        push(true);
        chats::request_all();
        crate::bridge::refresh_session_rows();
    }
}

/// A file was opened in Live: on a grid without the Live widget, add it (a toast when there is no room).
pub fn show_live() {
    let missing = STATE.with(|s| {
        let s = s.borrow();
        is_grid(&s.arrangement) && s.cells.iter().all(|c| c.id != "live")
    });
    if missing {
        edit(|cells| layout::add(cells, "live"), FULL);
    }
}

/// Runs an edit; on success the layout becomes the user's "grid" arrangement and is saved, otherwise the
/// widget snaps back and `refused` shows as a toast.
fn edit(change: impl FnOnce(&mut Vec<Cell>) -> bool, refused: &str) {
    let done = STATE.with(|s| change(&mut s.borrow_mut().cells));
    if done {
        save();
    } else {
        toast(refused);
    }
    push(true);
}

fn toast(text: &str) {
    if !text.is_empty() {
        with_window(|w| w.global::<GridUi>().set_toast(text.into()));
    }
}

fn save() {
    let text = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let text = layout::serialize(&s.cells);
        s.arrangement = "grid".into();
        s.saved.clone_from(&text);
        text
    });
    with_window(|w| w.global::<Look>().set_arrangement("grid".into()));
    crate::settings::patch_setting("appearance.gridLayout", Value::String(text));
    crate::settings::patch_setting("appearance.arrangement", Value::String("grid".into()));
}

fn with_window(f: impl FnOnce(&AppWindow)) {
    let window = STATE.with(|s| s.borrow().window.as_ref().and_then(slint::Weak::upgrade));
    if let Some(window) = window {
        f(&window);
    }
}

fn to_ui(s: &State, cell: Option<&Cell>, id: &str) -> GridCell {
    GridCell {
        id: SharedString::from(id),
        title: SharedString::from(chats::title(s, cell, id)),
        shown: cell.is_some(),
        col: cell.map_or(0, |c| c.col),
        row: cell.map_or(0, |c| c.row),
        w: cell.map_or(1, |c| c.w),
        h: cell.map_or(1, |c| c.h),
        slot: slots::number(id),
        // The main chat's "pin" is the open session, so hovering its row lights it up too.
        pin: SharedString::from(match cell {
            Some(_) if id == "chat" => s.active.as_deref().unwrap_or_default(),
            Some(c) => c.pin.as_str(),
            None => "",
        }),
    }
}

/// Replaces a model's rows in place when the count is unchanged, so repeated widgets keep their state.
fn sync<T: Clone + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if model.row_count() == rows.len() {
        for (index, row) in rows.into_iter().enumerate() {
            model.set_row_data(index, row);
        }
    } else {
        model.set_vec(rows);
    }
}

/// Copies the placement into `GridUi`. `end_drag` also ends any drag/resize, so a refused move snaps back
/// (title refreshes from session events leave a drag in flight alone).
fn push(end_drag: bool) {
    // Pinned sessions are open as live chats in the core (`bridge/panes.rs`); the main chat's own is not.
    let pins: Vec<String> = STATE.with(|s| {
        let s = s.borrow();
        s.cells
            .iter()
            .filter(|c| is_grid(&s.arrangement) && !c.pin.is_empty())
            .filter(|c| s.active.as_deref() != Some(c.pin.as_str()))
            .map(|c| c.pin.clone())
            .collect()
    });
    crate::bridge::sync_panes(&pins);
    let (fixed, widgets, hidden, peeks, live) = STATE.with(|s| {
        let s = s.borrow();
        let find = |id: &str| to_ui(&s, s.cells.iter().find(|c| c.id == id), id);
        let fixed = [
            "sessions", "chat", "files", "terminal", "git", "live", "overview", "work",
        ]
        .map(find);
        let widgets: Vec<GridCell> = s.cells.iter().map(|c| to_ui(&s, Some(c), c.id)).collect();
        let hidden: Vec<GridCell> = layout::hidden(&s.cells)
            .into_iter()
            .map(|id| to_ui(&s, None, id))
            .collect();
        let live = is_grid(&s.arrangement).then(|| s.cells.iter().any(|c| c.id == "live"));
        (fixed, widgets, hidden, chats::views(&s), live)
    });
    let models = STATE.with(|s| {
        let s = s.borrow();
        (s.widgets.clone(), s.peeks.clone())
    });
    sync(&models.0, widgets);
    sync(&models.1, peeks);
    with_window(|window| {
        let ui = window.global::<GridUi>();
        let [sessions, chat, files, terminal, git, live_cell, overview, work] = fixed;
        ui.set_sessions(sessions);
        ui.set_chat(chat);
        ui.set_files(files);
        ui.set_terminal(terminal);
        ui.set_git(git);
        ui.set_live(live_cell);
        ui.set_overview(overview);
        ui.set_work(work);
        ui.set_hidden(ModelRc::new(VecModel::from(hidden)));
        ui.set_cols(layout::COLS);
        ui.set_rows(layout::ROWS);
        if end_drag {
            ui.set_drag_id(SharedString::new());
            ui.set_size_id(SharedString::new());
        }
        // Rust renders the Live view only while it is on screen.
        if let Some(live) = live {
            window.global::<LiveUi>().set_active(live);
        }
    });
}
