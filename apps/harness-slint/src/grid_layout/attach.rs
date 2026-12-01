//! Files and images attached to an extra chat's next message: the paperclip opens the file picker, Ctrl+V in
//! its prompt box pastes a clipboard image. Sent with the message as ACP context items, like the main composer.

use std::path::PathBuf;

use harness_core_api::ContextItem;
use slint::SharedString;

use super::{State, STATE};
use crate::ui::{GridUi, PeekOption};

pub(super) fn wire(ui: &GridUi<'_>) {
    ui.on_pane_attach(|session| {
        let session = session.to_string();
        let start = PathBuf::from(crate::bridge::workspace_path());
        // 系统文件选择框会阻塞，放在后台线程，选好后回到事件循环。
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new();
            if start.is_dir() {
                dialog = dialog.set_directory(&start);
            }
            if let Some(paths) = dialog.pick_files() {
                let _ = slint::invoke_from_event_loop(move || add(&session, paths));
            }
        });
    });
    ui.on_pane_paste(|session| {
        let session = session.to_string();
        crate::chat::paste_image_to(move |path| add(&session, vec![path]))
    });
    ui.on_pane_unattach(|session, index| {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let Ok(mut index) = usize::try_from(index) else {
                return;
            };
            // Chips list the files first, then the sessions / skills from the "@" popup.
            if let Some(list) = s.files.get_mut(session.as_str()) {
                if index < list.len() {
                    list.remove(index);
                    return;
                }
                index -= list.len();
            }
            if let Some(list) = s.extras.get_mut(session.as_str()) {
                if index < list.len() {
                    list.remove(index);
                }
            }
        });
        super::panes_changed();
    });
    // 修复：额外聊天的 + 菜单没有白板；画好的图附到这个组件（`chat/whiteboard.rs` `open_for_pane`）。
    ui.on_pane_whiteboard(|session| {
        if !session.is_empty() {
            crate::chat::open_whiteboard_for_pane(&session);
        }
    });
    // 修复：额外聊天的计时器从组件看到会话运行时才开始数；改为读回合真正开始的时间（和主聊天一样）。
    ui.on_pane_turn_secs(|session| crate::turn_clock::secs_of(&session));
    // Mode / model / effort pickers and the queue of an extra chat (`bridge/panes/options.rs`).
    ui.on_pane_pick(|session, which, id| crate::bridge::pane_pick(&session, &which, &id));
    ui.on_pane_queue(|session, action, id| crate::bridge::pane_queue(&session, &action, &id));
    ui.on_pane_queue_edit(|session, id, text| crate::bridge::pane_queue_edit(&session, &id, &text));
    ui.on_pane_queue_move(|session, id, delta| {
        crate::bridge::pane_queue_move(&session, &id, delta);
    });
    // 修复：额外聊天不能换 agent；agent 选择和主聊天一样走 SetStickyAgent（只改这个会话）。
    ui.on_pane_agent(|session, agent| {
        if session.is_empty() {
            return;
        }
        crate::bridge::send(crate::core::Command::SetStickyAgent {
            session: session.to_string(),
            agent: agent.to_string(),
        });
    });
}

/// A file (whiteboard drawing) attached to `session`'s next message.
pub fn attach_to_pane(session: &str, path: PathBuf) {
    add(session, vec![path]);
}

/// A session or skill picked in `session`'s "@" popup, sent with its next message.
pub fn attach_context(session: &str, label: String, item: ContextItem) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let list = s.extras.entry(session.to_owned()).or_default();
        if !list.iter().any(|(_, known)| *known == item) {
            list.push((label, item));
        }
    });
    super::panes_changed();
}

fn add(session: &str, paths: Vec<PathBuf>) {
    STATE.with(|s| {
        s.borrow_mut()
            .files
            .entry(session.to_owned())
            .or_default()
            .extend(paths);
    });
    super::panes_changed();
}

/// The attachments of `session`'s next message, removed (they go with it).
pub(super) fn take(session: &str) -> Vec<ContextItem> {
    let (paths, extras) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        (s.files.remove(session), s.extras.remove(session))
    });
    let extras = extras.unwrap_or_default().into_iter().map(|(_, item)| item);
    paths
        .unwrap_or_default()
        .into_iter()
        .map(|path| {
            let path = path.to_string_lossy().into_owned();
            match crate::chat::image_mime(&path) {
                Some(mime) => ContextItem::Image {
                    path: Some(path),
                    data_base64: None,
                    mime: mime.to_owned(),
                },
                None => ContextItem::File { path },
            }
        })
        .chain(extras)
        .collect()
}

/// Chips of `session`'s attachments.
pub(super) fn chips(s: &State, session: &str) -> Vec<PeekOption> {
    let files = s.files.get(session).into_iter().flatten().map(|path| {
        let full = path.to_string_lossy();
        PeekOption {
            id: SharedString::from(full.as_ref()),
            label: path
                .file_name()
                .map_or_else(|| full.to_string(), |n| n.to_string_lossy().into_owned())
                .into(),
            marked: crate::chat::image_mime(&full).is_some(),
        }
    });
    let extras = s
        .extras
        .get(session)
        .into_iter()
        .flatten()
        .map(|(label, _)| PeekOption {
            id: SharedString::from(label.as_str()),
            label: SharedString::from(label.as_str()),
            marked: false,
        });
    files.chain(extras).collect()
}
