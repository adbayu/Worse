//! Dock of an extra chat (mode / model / effort pickers, queue, steer), sent like the main composer's
//! (`bridge/dock/pickers.rs`, `bridge/dock.rs`) but for the widget's own session instead of the open one.
//! 修复：额外聊天只有模型选择；现在模式 / 模型 / 努力程度、深度研究 / PRD / Code mode、队列和 Steer 都和主聊天一样。

use super::{with_state, Command, Event, PaneShow, PANES};

/// Picker values of an extra chat's session (its last `Event::SessionOptions`).
#[derive(Clone, Default, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct PaneOptions {
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Config option ids behind the effort / model pickers (`None` model = `session/set_model`).
    pub effort_id: Option<String>,
    pub model_id: Option<String>,
    pub modes: Vec<(String, String)>,
    pub models: Vec<(String, String)>,
    pub efforts: Vec<(String, String)>,
    pub pending: bool,
    pub locked: bool,
    pub machine: bool,
}

/// Applies the session's options to its extra chat.
pub(super) fn apply(show: &mut PaneShow, event: Event) {
    if let Event::SessionOptions {
        mode,
        model,
        effort,
        effort_id,
        model_id,
        modes,
        models,
        efforts,
        pending,
        locked,
        machine,
        ..
    } = event
    {
        show.options = PaneOptions {
            mode,
            model,
            effort,
            effort_id,
            model_id,
            modes,
            models,
            efforts,
            pending,
            locked,
            machine,
        };
    }
}

fn show_of(session: &str) -> Option<PaneShow> {
    PANES.with(|p| {
        p.try_borrow()
            .ok()
            .and_then(|p| p.get(session).map(|pane| pane.show.clone()))
    })
}

/// Mode / model / effort picked in the extra chat of `session` (same ids as `DockUi.pick-option`).
pub fn pane_pick(session: &str, which: &str, id: &str) {
    let Some(show) = show_of(session) else {
        return;
    };
    let session = session.to_owned();
    if which == "mode" && id.starts_with("harness:") && id != "harness:machine" {
        let mut modes = None;
        with_state(|s| {
            if s.toggle_pane_mode(&session, id) {
                modes = Some(s.pane_modes(&session, &show.sticky));
            }
        });
        if let Some(modes) = modes {
            PANES.with(|p| {
                if let Some(pane) = p.borrow_mut().get_mut(&session) {
                    pane.show.modes = modes;
                }
            });
            crate::grid_layout::panes_changed();
        }
        return;
    }
    let o = show.options;
    let value = id.to_owned();
    let send = super::super::send;
    match which {
        "mode" if value == "harness:machine" => send(Command::SetMachine { session, on: true }),
        "mode" => {
            if o.machine {
                send(Command::SetMachine {
                    session: session.clone(),
                    on: false,
                });
            }
            send(Command::SetMode {
                session,
                mode: value,
            });
        }
        "model" => send(match o.model_id {
            Some(option) => Command::SetConfigOption {
                session,
                id: option,
                value,
            },
            None => Command::SetModel {
                session,
                model: value,
            },
        }),
        "effort" => {
            if let Some(option) = o.effort_id {
                send(Command::SetConfigOption {
                    session,
                    id: option,
                    value,
                });
            }
        }
        _ => {}
    }
}

/// Queued message of an extra chat: "steer" runs it next, "remove" cancels it.
pub fn pane_queue(session: &str, action: &str, id: &str) {
    let session = session.to_owned();
    let id = id.to_owned();
    match action {
        "steer" => super::super::send(Command::RunQueuedNow { session, id }),
        "remove" => super::super::send(Command::CancelQueued { session, id }),
        _ => {}
    }
}

/// Send while editing a queued message of an extra chat: replaces its text (`EditQueued`, like the main dock).
/// False when it already left the queue (it started): the widget then sends the text as a new message.
pub fn pane_queue_edit(session: &str, id: &str, text: &str) -> bool {
    let queued = show_of(session).is_some_and(|show| show.queue.iter().any(|(q, _)| q == id));
    if queued {
        super::super::send(Command::EditQueued {
            session: session.to_owned(),
            id: id.to_owned(),
            text: text.to_owned(),
        });
    }
    queued
}

/// Grip drag in an extra chat's queue: moves `id` by `delta` rows and sends the whole order once.
pub fn pane_queue_move(session: &str, id: &str, delta: i32) {
    let Some(show) = show_of(session) else {
        return;
    };
    let mut ids: Vec<String> = show.queue.into_iter().map(|(id, _)| id).collect();
    let Some(from) = ids.iter().position(|q| q == id) else {
        return;
    };
    let last = i64::try_from(ids.len()).unwrap_or(i64::MAX) - 1;
    let to = (i64::try_from(from).unwrap_or_default() + i64::from(delta)).clamp(0, last.max(0));
    let to = usize::try_from(to).unwrap_or_default();
    if to == from {
        return;
    }
    let moved = ids.remove(from);
    ids.insert(to, moved);
    super::super::send(Command::ReorderQueued {
        session: session.to_owned(),
        ids,
    });
}

/// The session's sticky agent and the context items of its modes, for a message from its extra chat.
pub fn pane_send_context(
    session: &str,
    context: &mut Vec<harness_core_api::ContextItem>,
) -> String {
    let sticky = show_of(session).map(|s| s.sticky).unwrap_or_default();
    with_state(|s| s.pane_mode_context(session, &sticky, context));
    sticky
}
