//! Chat widgets linked to sessions: drop a session row on the grid (or Ctrl+click it) to show it in an extra
//! chat widget, hover a row or a widget to light up its partner, and "Open" an extra chat to swap it into the
//! main chat. Extra chats show glances refreshed from `Command::PeekSession` and send prompts to their session.

use slint::{ModelRc, SharedString, VecModel};

use super::layout::{self, Cell};
use super::slots::{self, Drop};
use super::{is_grid, push, save, toast, State, STATE};
use crate::core::{Command, Peek};
use crate::ui::{GridUi, PaneDock, PeekLine, PeekView, QueueRow};

/// What an extra chat shows of its session.
#[derive(Clone, Default)]
pub(super) struct Glance {
    agent: String,
    running: bool,
    lines: Vec<(bool, String)>,
}

/// Idle pinned sessions are refreshed every this many ticks (a running one every tick).
const IDLE_TICKS: u32 = 5;

pub(super) fn wire(ui: &GridUi<'_>) {
    ui.on_link(|session, col, row| {
        let session = session.to_string();
        place(&session, |cells, active| {
            slots::drop_at(cells, &session, active, (col, row))
        });
    });
    ui.on_open_new(|session| {
        let session = session.to_string();
        place(&session, |cells, active| {
            slots::open_new(cells, &session, active)
        });
    });
    ui.on_focus(|id| {
        let pin = STATE.with(|s| {
            let s = s.borrow();
            s.cells
                .iter()
                .find(|c| c.id == id.as_str())
                .map(|c| c.pin.clone())
        });
        // 打开钉着的会话：主聊天切换过去，原来的会话由 session_opened 换进这个组件。
        if let Some(pin) = pin.filter(|p| !p.is_empty()) {
            crate::bridge::open_session(&pin);
        }
    });
    // 修复：额外的聊天组件只能看不能发；现在可直接输入，发到该组件钉着的会话（agent 留空，由 hub 用会话自己的粘滞 agent）。
    ui.on_send_to(|session, text| {
        let text = text.trim().to_owned();
        let has_files = STATE.with(|s| {
            let s = s.borrow();
            s.files.contains_key(session.as_str()) || s.extras.contains_key(session.as_str())
        });
        if session.is_empty() || (text.is_empty() && !has_files) {
            return;
        }
        let session = session.to_string();
        let mut context = super::attach::take(&session);
        // 修复：额外聊天发送时没有带上深度研究 / PRD / Code mode；现在和主聊天一样附加会话的模式。
        crate::bridge::pane_send_context(&session, &mut context);
        crate::bridge::send(if context.is_empty() {
            Command::Send {
                session: session.clone(),
                agent: String::new(),
                text,
            }
        } else {
            Command::SendContext {
                session: session.clone(),
                agent: String::new(),
                text,
                context,
            }
        });
        super::panes_changed();
        // 实时视图会收到会话自己的事件；没有实时视图时才刷新摘要。
        if crate::bridge::pane_view(&session).is_none() {
            crate::bridge::send(Command::PeekSession { session });
        }
    });
    // Steer from an extra chat: runs right after the current turn, with its agent and modes (main `steer`).
    ui.on_pane_steer(|session, text| {
        let text = text.trim().to_owned();
        let mut context = super::attach::take(&session);
        if session.is_empty() || (text.is_empty() && context.is_empty()) {
            return;
        }
        let session = session.to_string();
        let agent = crate::bridge::pane_send_context(&session, &mut context);
        crate::bridge::send(Command::Steer {
            session,
            agent,
            text,
            context,
        });
        super::panes_changed();
    });
    ui.on_pane_permission(|session, request, option| {
        crate::bridge::pane_permission(&session, request, &option);
    });
    ui.on_pane_stop(|session| {
        crate::bridge::send(Command::Cancel {
            session: session.to_string(),
        });
    });
    ui.on_open_link(|url| crate::chat::open_link(&url));
    ui.on_refresh_peeks(|| {
        let due: Vec<String> = STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.tick = s.tick.wrapping_add(1);
            let tick = s.tick;
            s.cells
                .iter()
                .filter(|c| !c.pin.is_empty() && crate::bridge::pane_view(&c.pin).is_none())
                .filter(|c| {
                    s.glances
                        .get(&c.pin)
                        .map_or(true, |g| g.running || tick % IDLE_TICKS == 0)
                })
                .map(|c| c.pin.clone())
                .collect()
        });
        for session in due {
            crate::bridge::send(Command::PeekSession { session });
        }
    });
}

/// Runs a session drop / "open in a new chat"; a refused one leaves the grid as it was and shows a toast.
fn place(session: &str, change: impl FnOnce(&mut Vec<Cell>, Option<&str>) -> Drop) {
    let (result, changed) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let before = s.cells.clone();
        let active = s.active.clone();
        let result = change(&mut s.cells, active.as_deref());
        if matches!(result, Drop::Refused(_)) {
            s.cells = before;
            return (result, false);
        }
        let changed = s.cells != before;
        (result, changed)
    });
    if changed {
        save();
    }
    match result {
        Drop::Main => crate::bridge::open_session(session),
        Drop::Pinned => {
            crate::bridge::send(Command::PeekSession {
                session: session.to_owned(),
            });
            crate::bridge::refresh_session_rows();
        }
        Drop::Refused(text) => toast(text),
    }
    push(true);
}

/// Asks for the tail of every pinned session (after the layout was loaded or changed).
pub(super) fn request_all() {
    let pins: Vec<String> = STATE.with(|s| {
        s.borrow()
            .cells
            .iter()
            .filter(|c| !c.pin.is_empty())
            .map(|c| c.pin.clone())
            .collect()
    });
    for session in pins {
        crate::bridge::send(Command::PeekSession { session });
    }
}

/// Chat widget showing `session` for its sidebar row: 1 the main chat, 2..4 an extra chat, 0 none.
pub fn slot_of(session: &str, active: bool) -> i32 {
    STATE.with(|s| {
        let s = s.borrow();
        if !is_grid(&s.arrangement) {
            return 0;
        }
        if active {
            return i32::from(s.cells.iter().any(|c| c.id == "chat"));
        }
        s.cells
            .iter()
            .find(|c| c.pin == session)
            .map_or(0, |c| slots::number(c.id))
    })
}

/// The main chat opened `opened` (bridge, inside its state borrow): an extra chat that showed it gets the
/// previous session instead.
pub fn session_opened(opened: &str, previous: Option<&str>) {
    let swapped = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.active = Some(opened.to_owned());
        is_grid(&s.arrangement) && slots::swap_in(&mut s.cells, opened, previous)
    });
    if swapped {
        save();
        if let Some(previous) = previous.filter(|p| *p != opened) {
            // bridge 正借用中：send 会推迟到事件循环的下一轮。
            crate::bridge::send(Command::PeekSession {
                session: previous.to_owned(),
            });
        }
    }
    push(swapped);
}

/// Session titles changed (sidebar refresh): widget titles follow.
pub fn sessions_changed(order: &[(String, String)], active: Option<&str>) {
    let changed = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let mut changed = s.active.as_deref() != active;
        s.active = active.map(str::to_owned);
        for (id, title) in order {
            if s.titles.get(id) != Some(title) {
                s.titles.insert(id.clone(), title.clone());
                changed = true;
            }
        }
        changed && is_grid(&s.arrangement)
    });
    if changed {
        push(false);
    }
}

/// The live state of an extra chat changed (`bridge/panes.rs`: running, permission card, queue): its widget
/// follows. Its transcript rows update by themselves.
pub fn panes_changed() {
    let (model, rows) = STATE.with(|s| {
        let s = s.borrow();
        (s.peeks.clone(), views(&s))
    });
    super::sync(&model, rows);
}

/// Reply to `Command::PeekSession`.
pub fn peek(peek: &Peek, agent: &str) {
    let shown = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if !s.cells.iter().any(|c| c.pin == peek.session) {
            return false;
        }
        if !peek.title.is_empty() {
            s.titles.insert(peek.session.clone(), peek.title.clone());
        }
        let glance = Glance {
            agent: agent.to_owned(),
            running: peek.running,
            lines: peek.lines.clone(),
        };
        s.glances.insert(peek.session.clone(), glance);
        true
    });
    if shown {
        push(false);
    }
}

fn session_title(s: &State, session: &str) -> String {
    s.titles
        .get(session)
        .filter(|t| !t.is_empty())
        .cloned()
        .unwrap_or_else(|| "Untitled session".to_owned())
}

/// Widget title: chat widgets show their session's title.
pub(super) fn title(s: &State, cell: Option<&Cell>, id: &str) -> String {
    match (slots::number(id), cell) {
        (1, Some(_)) if s.active.is_some() => {
            session_title(s, s.active.as_deref().unwrap_or_default())
        }
        (2.., Some(c)) if !c.pin.is_empty() => session_title(s, &c.pin),
        (2.., Some(_)) => "Chat · drop a session here".to_owned(),
        (2.., None) => "Another chat".to_owned(),
        _ => layout::title(id).to_owned(),
    }
}

/// Bodies of the extra chat widgets.
pub(super) fn views(s: &State) -> Vec<PeekView> {
    s.cells
        .iter()
        .filter(|c| slots::number(c.id) > 1)
        .map(|c| {
            let glance = s.glances.get(&c.pin).cloned().unwrap_or_default();
            let (chat, show) = crate::bridge::pane_view(&c.pin).unzip();
            let show = show.unwrap_or_default();
            let lines: Vec<PeekLine> = glance
                .lines
                .iter()
                .map(|(user, text)| PeekLine {
                    user: *user,
                    text: SharedString::from(text.as_str()),
                })
                .collect();
            // 修复：额外的聊天组件只有摘要；有实时视图（bridge/panes.rs）时显示完整对话和它自己的状态。
            let live = chat.is_some();
            let dock = dock_of(&show);
            let usage = super::usage::of(s, &show);
            PeekView {
                cell: super::to_ui(s, Some(c), c.id),
                session: SharedString::from(c.pin.as_str()),
                agent: SharedString::from(if live && !show.agent.is_empty() {
                    show.agent.as_str()
                } else {
                    glance.agent.as_str()
                }),
                running: if live { show.running } else { glance.running },
                loaded: show.loaded || (!live && s.glances.contains_key(&c.pin)),
                lines: ModelRc::new(VecModel::from(lines)),
                live,
                chat: chat.unwrap_or_default(),
                paused: show.paused,
                queued: show.queued,
                perm_visible: show.perm_visible,
                perm_request: show.perm_request,
                perm_title: SharedString::from(show.perm_title.as_str()),
                perm_detail: SharedString::from(show.perm_detail.as_str()),
                perm_options: ModelRc::new(VecModel::from(show.perm_options)),
                sticky: SharedString::from(show.sticky.as_str()),
                dock,
                usage,
                files: ModelRc::new(VecModel::from(super::attach::chips(s, &c.pin))),
            }
        })
        .collect()
}

/// What an extra chat's composer reads (the main composer reads the same from `DockUi`).
fn dock_of(show: &crate::bridge::PaneShow) -> PaneDock {
    let o = &show.options;
    let agy = crate::bridge::pane_agy(&show.sticky);
    let sv = |text: &str| SharedString::from(text);
    PaneDock {
        modes: crate::bridge::pane_rows(&o.modes),
        models: crate::bridge::pane_rows(&o.models),
        efforts: if agy {
            ModelRc::default()
        } else {
            crate::bridge::pane_rows(&o.efforts)
        },
        mode: sv(o.mode.as_deref().unwrap_or_default()),
        model: sv(o.model.as_deref().unwrap_or_default()),
        effort: sv(o.effort.as_deref().unwrap_or_default()),
        mode_name: sv(&crate::bridge::pane_mode_name(
            &o.modes,
            o.mode.as_deref(),
            o.machine,
            show.modes,
        )),
        model_name: sv(&crate::bridge::pane_chosen(&o.models, o.model.as_deref())),
        effort_name: if agy {
            SharedString::new()
        } else {
            sv(&crate::bridge::pane_chosen(&o.efforts, o.effort.as_deref()))
        },
        locked: o.locked,
        pending: o.pending,
        machine: o.machine,
        research: show.modes.research,
        prd: show.modes.prd,
        code_mode: show.modes.code,
        code_mode_supported: show.modes.code_supported,
        queue: ModelRc::new(VecModel::from(
            show.queue
                .iter()
                .map(|(id, text)| QueueRow {
                    id: sv(id),
                    text: sv(text),
                })
                .collect::<Vec<_>>(),
        )),
    }
}
