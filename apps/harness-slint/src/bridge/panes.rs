//! Extra live chats: grid chat widgets pinned to sessions show their session like the main chat (transcript, tool
//! rows, thinking, permission requests, queue), several at once. The core streams their events like the main
//! session's (`Command::OpenPane`); each pane keeps its own transcript bookkeeping here and is swapped into
//! `UiState` while one of its events (or a row action under the pointer) is applied, so the main chat's row code
//! renders it unchanged. Window-level state (running, permission card) is kept per pane in [`PaneShow`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::{
    history, one_line, thumbs, tool_status, turn_status, turns, with_state, ChatItem, Command,
    Event, Item, ItemId, MdBlock, PermOption, PermissionOptionKind, SessionId, UiState,
};
use crate::ui::GridUi;

/// Window-level state of an extra chat (the main chat keeps these on `AppWindow`).
#[derive(Clone, Default, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct PaneShow {
    pub loaded: bool,
    pub running: bool,
    pub paused: bool,
    pub queued: i32,
    pub agent: String,
    pub perm_visible: bool,
    pub perm_request: i32,
    pub perm_title: String,
    pub perm_detail: String,
    pub perm_options: Vec<PermOption>,
    /// The session's agent id, its pickers, sticky Harness modes and queued messages (id, text).
    pub sticky: String,
    pub options: options::PaneOptions,
    pub modes: super::dock::PaneModes,
    pub queue: Vec<(String, String)>,
    /// Context window of the session: tokens used and the window size (0 = not reported).
    pub usage: (u64, u64),
}

mod options;
pub use options::{pane_pick, pane_queue, pane_queue_edit, pane_queue_move, pane_send_context};

/// One extra chat: the `UiState` fields it swaps in, plus what it shows.
#[derive(Default)]
struct Pane {
    chat: Rc<VecModel<ChatItem>>,
    rows: HashMap<ItemId, usize>,
    texts: HashMap<ItemId, String>,
    blocks: HashMap<ItemId, Rc<VecModel<MdBlock>>>,
    thumbs: thumbs::Thumbs,
    turn: turns::TurnState,
    perm_choices: Vec<(String, PermissionOptionKind)>,
    active: Option<SessionId>,
    sticky: String,
    show: PaneShow,
}

impl Pane {
    fn new(session: &str) -> Self {
        Self {
            turn: turns::TurnState::for_pane(),
            active: Some(session.to_owned()),
            ..Self::default()
        }
    }
}

thread_local! {
    static PANES: RefCell<HashMap<SessionId, Pane>> = RefCell::new(HashMap::new());
    /// Session the main chat asked to open and has not received yet: it is never an extra chat.
    static MAIN_OPENING: RefCell<Option<SessionId>> = const { RefCell::new(None) };
}

fn main_opening_is(session: &str) -> bool {
    MAIN_OPENING.with(|m| m.borrow().as_deref() == Some(session))
}

/// The main chat asked to open `session` (`OpenSession` / `OpenSessionAll`).
pub(super) fn main_opening(session: &str) {
    MAIN_OPENING.with(|m| *m.borrow_mut() = Some(session.to_owned()));
}

fn take(session: &str) -> Option<Pane> {
    PANES.with(|p| p.borrow_mut().remove(session))
}

fn put(session: SessionId, pane: Pane) {
    PANES.with(|p| {
        p.borrow_mut().insert(session, pane);
    });
}

/// The transcript and state an extra chat widget shows (grid, `grid_layout/chats.rs`).
pub fn pane_view(session: &str) -> Option<(ModelRc<ChatItem>, PaneShow)> {
    PANES.with(|p| {
        let p = p.try_borrow().ok()?;
        let pane = p.get(session)?;
        Some((ModelRc::from(pane.chat.clone()), pane.show.clone()))
    })
}

/// The grid's extra chats now show `pins`: newly pinned sessions are opened as live views, unpinned ones closed.
pub fn sync_panes(pins: &[String]) {
    let (opened, closed) = PANES.with(|p| {
        let mut p = p.borrow_mut();
        let closed: Vec<SessionId> = p.keys().filter(|k| !pins.contains(k)).cloned().collect();
        for session in &closed {
            p.remove(session);
        }
        let mut opened = Vec::new();
        for session in pins {
            // 修复：主聊天正在打开的会话不能再作为额外聊天打开，否则它的 SessionOpened 会被组件吞掉，主聊天一直不加载。
            if !session.is_empty() && !p.contains_key(session) && !main_opening_is(session) {
                p.insert(session.clone(), Pane::new(session));
                opened.push(session.clone());
            }
        }
        (opened, closed)
    });
    for session in closed {
        super::send(Command::ClosePane { session });
    }
    for session in opened {
        super::send(Command::OpenPane { session });
    }
}

/// The main chat opens `session`: it stops being an extra chat (returns whether it was one).
pub(super) fn forget(session: &str) -> bool {
    take(session).is_some()
}

/// Runs `f` with the extra chat under the pointer (`GridUi.pane`) swapped in, else on the main chat.
pub(super) fn with_context(f: impl FnOnce(&mut UiState)) {
    with_state(|s| {
        let session = s.window.global::<GridUi>().get_pane().to_string();
        match take(&session).filter(|_| !s.is_active(&session)) {
            Some(mut pane) => {
                s.swap_pane(&mut pane);
                f(s);
                s.swap_pane(&mut pane);
                put(session, pane);
            }
            None => f(s),
        }
    });
}

/// Permission answer from an extra chat: an option id, "allow" (the agent's allow option) or "" (deny once).
pub fn pane_permission(session: &str, request: i32, option: &str) {
    let Ok(request) = u64::try_from(request) else {
        return;
    };
    with_state(|s| {
        let Some(mut pane) = take(session) else {
            return;
        };
        s.swap_pane(&mut pane);
        match option {
            "allow" => s.answer_permission(request, true),
            "" => s.answer_permission(request, false),
            id => s.send(Command::ChoosePermission {
                session: session.to_owned(),
                request,
                option_id: id.to_owned(),
            }),
        }
        s.swap_pane(&mut pane);
        put(session.to_owned(), pane);
    });
}

/// Session an event belongs to, for the kinds an extra chat shows.
fn event_session(event: &Event) -> Option<&str> {
    match event {
        Event::SessionOpened { session, .. } => Some(&session.id),
        Event::ItemAdded { session, .. }
        | Event::TextDelta { session, .. }
        | Event::TurnEnded { session, .. }
        | Event::ToolUpdated { session, .. }
        | Event::ToolTitle { session, .. }
        | Event::ToolDetail { session, .. }
        | Event::Thought { session, .. }
        | Event::PermissionRequested { session, .. }
        | Event::PermissionChoices { session, .. }
        | Event::PermissionCleared { session, .. }
        | Event::Sticky { session, .. }
        | Event::Running { session, .. }
        | Event::Queue { session, .. }
        | Event::Paused { session, .. }
        | Event::Usage { session, .. }
        | Event::SessionOptions { session, .. } => Some(session),
        _ => None,
    }
}

fn index_of(request: u64) -> i32 {
    i32::try_from(request).unwrap_or(i32::MAX)
}

impl UiState {
    fn swap_pane(&mut self, pane: &mut Pane) {
        std::mem::swap(&mut self.chat, &mut pane.chat);
        std::mem::swap(&mut self.rows, &mut pane.rows);
        std::mem::swap(&mut self.texts, &mut pane.texts);
        std::mem::swap(&mut self.blocks, &mut pane.blocks);
        std::mem::swap(&mut self.thumbs, &mut pane.thumbs);
        std::mem::swap(&mut self.turn, &mut pane.turn);
        std::mem::swap(&mut self.perm_choices, &mut pane.perm_choices);
        std::mem::swap(&mut self.active, &mut pane.active);
        std::mem::swap(&mut self.sticky, &mut pane.sticky);
    }

    /// Applies an event of an extra chat's session to that chat; any other event is handed back.
    pub(super) fn route_pane(&mut self, event: Event) -> Option<Event> {
        // 修复：原来用 `event_session(&event)?`，不属于单个会话的事件（Sessions、Agents、Settings、Error…）
        // 会返回 None，被 pump 当成“已由额外聊天处理”而丢弃，导致侧栏会话列表和 agent 列表全空。
        let Some(session) = event_session(&event).map(str::to_owned) else {
            return Some(event);
        };
        // 修复：主聊天请求打开的会话即使还钉在组件上（启动时或切换中），它的事件也归主聊天。
        if main_opening_is(&session) {
            if matches!(event, Event::SessionOpened { .. }) {
                MAIN_OPENING.with(|m| m.borrow_mut().take());
                if take(&session).is_some() {
                    self.send(Command::ClosePane {
                        session: session.clone(),
                    });
                }
            }
            return Some(event);
        }
        if self.is_active(&session) {
            return Some(event);
        }
        let Some(mut pane) = take(&session) else {
            return Some(event);
        };
        let before = pane.show.clone();
        self.swap_pane(&mut pane);
        self.apply_pane(&mut pane.show, event);
        self.swap_pane(&mut pane);
        let changed = pane.show != before;
        put(session, pane);
        if changed {
            crate::grid_layout::panes_changed();
        }
        None
    }

    fn pane_push(&mut self, id: ItemId, item: &Item) {
        self.finish_thought();
        let row = self.chat_item(id, item);
        let index = self.chat.row_count();
        self.rows.insert(id, index);
        self.chat.push(row);
        self.mark_continued(index);
        self.regroup(index);
        self.sync_streaming(index);
    }

    // One flat match over the event kinds an extra chat shows; each arm is short.
    #[allow(clippy::too_many_lines)]
    fn apply_pane(&mut self, show: &mut PaneShow, event: Event) {
        match event {
            Event::SessionOpened {
                session,
                items,
                sticky,
                queued,
                paused,
                ..
            } => {
                self.rows.clear();
                self.texts.clear();
                self.blocks.clear();
                self.thumbs.clear_rows();
                self.chat.set_vec(Vec::new());
                self.turn = turns::TurnState::for_pane();
                let start = items.len().saturating_sub(history::WINDOW);
                for (id, item) in &items[start..] {
                    self.pane_push(*id, item);
                }
                show.agent = self.agent_name(&sticky);
                show.modes = self.pane_modes(&session.id, &sticky);
                show.sticky.clone_from(&sticky);
                self.sticky = sticky;
                show.queued = i32::try_from(queued.len()).unwrap_or(i32::MAX);
                show.queue = queued
                    .iter()
                    .map(|q| (q.id.clone(), q.text.clone()))
                    .collect();
                show.paused = paused;
                show.perm_visible = false;
                show.loaded = true;
            }
            Event::ItemAdded { id, item, .. } => self.pane_push(id, &item),
            Event::TextDelta { id, text, .. } => self.append_text(id, &text),
            Event::TurnEnded { id, status, .. } => {
                self.update_row(id, |row| row.status = turn_status(status));
                self.finish_thought();
            }
            Event::ToolUpdated { id, status, .. } => {
                self.update_row(id, |row| row.status = tool_status(status));
            }
            Event::ToolTitle { id, title, .. } => {
                self.update_row(id, |row| row.title = one_line(&title).into());
            }
            Event::ToolDetail {
                id,
                kind,
                content,
                locations,
                raw_input,
                raw_output,
                ..
            } => self.tool_detail(
                id,
                kind.as_deref(),
                &content,
                &locations,
                raw_input.as_deref(),
                raw_output.as_deref(),
            ),
            Event::Thought { text, .. } => self.thought(&text),
            Event::PermissionRequested {
                request,
                title,
                detail,
                ..
            } => {
                show.perm_request = index_of(request);
                show.perm_title = title;
                show.perm_detail = detail;
                // 选项随后由 PermissionChoices 送达；先清掉上一个请求的选项，避免把旧 id 回答给新请求。
                show.perm_options.clear();
                self.perm_choices.clear();
                show.perm_visible = true;
            }
            Event::PermissionChoices {
                request, options, ..
            } if show.perm_request == index_of(request) => {
                show.perm_options = options
                    .iter()
                    .map(|o| PermOption {
                        id: o.id.as_str().into(),
                        label: o.name.as_str().into(),
                        kind: match o.kind {
                            PermissionOptionKind::AllowOnce => 0,
                            PermissionOptionKind::AllowAlways => 1,
                            PermissionOptionKind::RejectOnce => 2,
                            PermissionOptionKind::RejectAlways => 3,
                        },
                    })
                    .collect();
                self.perm_choices = options.into_iter().map(|o| (o.id, o.kind)).collect();
            }
            Event::PermissionCleared { request, .. } if show.perm_request == index_of(request) => {
                show.perm_visible = false;
            }
            Event::Sticky { session, agent } => {
                show.agent = self.agent_name(&agent);
                show.modes = self.pane_modes(&session, &agent);
                show.sticky.clone_from(&agent);
                self.sticky = agent;
            }
            Event::Running { running, .. } => {
                show.running = running;
                if !running {
                    self.finish_thought();
                }
            }
            Event::Queue { items, .. } => {
                show.queued = i32::try_from(items.len()).unwrap_or(i32::MAX);
                show.queue = items.into_iter().map(|q| (q.id, q.text)).collect();
            }
            Event::Paused { paused, .. } => show.paused = paused,
            // 修复：额外聊天的用量弹窗显示主聊天的上下文；现在记下这个会话自己的用量。
            Event::Usage { usage, .. } => show.usage = (usage.used, usage.size),
            event @ Event::SessionOptions { .. } => options::apply(show, event),
            _ => {}
        }
    }
}
