//! "/" and "@" popup of an extra chat widget's prompt box (`ui/layout/pane_composer.slint`): the main composer's
//! rows (`mention.rs`), picked into that widget's draft, attachments and agent instead of the main chat's.
//!
//! 修复：额外聊天里输入 / 和 @ 只插入字符，没有建议列表；现在和主聊天共用同一个弹出列表。

use harness_core_api::{ContextItem, SessionId};

use super::{
    run, sv, with_state, ChatState, ChatUi, Effect, MentionCandidate, SharedString, Target,
};
use crate::core::Command;

/// Slash actions that act on the main chat's transcript, so an extra chat does not list them.
pub(super) fn main_only(action: &str) -> bool {
    matches!(action, "findInTask" | "exportMarkdown" | "exportHtml")
}

/// What a pick does once the chat state borrow ended.
enum After {
    None,
    Effect(Effect),
    Attach(String, ContextItem),
    Agent(String),
}

impl ChatState {
    fn pane_draft_edited(&mut self, session: &str, draft: &str) {
        if self.mention_pane.as_deref() == Some(session) && self.pane_draft == draft {
            return;
        }
        if self.mention_pane.as_deref() != Some(session) {
            self.mention_pane = Some(session.to_owned());
            self.ui().set_mention_pane(sv(session));
        }
        draft.clone_into(&mut self.pane_draft);
        self.update_mention(draft);
    }

    fn pane_mention_pick(&mut self, session: &str, index: usize) -> (String, After) {
        let draft = self.pane_draft.clone();
        if self.mention_pane.as_deref() != Some(session) {
            return (draft, After::None);
        }
        let Some(target) = self.mention_targets.get(index).cloned() else {
            return (draft, After::None);
        };
        self.ui().set_mention_open(false);
        let head = draft
            .get(..self.mention_start)
            .unwrap_or_default()
            .to_string();
        let (next, after) = match target {
            Target::File(path) => (format!("{head}@{path} "), After::None),
            // agent：只切换这个额外聊天的会话（SetStickyAgent），不影响主聊天。
            Target::Agent(id) => (head, After::Agent(id)),
            // 压缩：发送 /compact 给这个会话（主聊天的 compactSession 只作用于主会话）。
            Target::Action(id) if id == "compactSession" => ("/compact".to_owned(), After::None),
            Target::Action(id) => (String::new(), After::Effect(Effect::Command(id))),
            Target::Session(id) => {
                let title = self
                    .sessions
                    .iter()
                    .find(|(sid, _)| *sid == id)
                    .map_or_else(|| id.clone(), |(_, t)| t.clone());
                let item = ContextItem::Session {
                    session_id: SessionId::new(id.as_str()),
                };
                (head, After::Attach(title, item))
            }
            Target::Slash(name) => (format!("/{name} "), After::None),
            Target::Skill(index) => match self.skills.get(index).cloned() {
                Some(MentionCandidate {
                    insert_text: Some(insert),
                    ..
                }) => (format!("{head}{insert} "), After::None),
                Some(skill) => (head, After::Attach(skill.label, skill.item)),
                None => (draft, After::None),
            },
            Target::Header => (draft, After::None),
        };
        self.pane_draft.clone_from(&next);
        (next, after)
    }
}

pub(super) fn wire(ui: &ChatUi<'_>) {
    ui.on_pane_draft_edited(|session, draft| {
        with_state(|s| s.pane_draft_edited(&session, &draft));
    });
    ui.on_pane_mention_pick(|session, index| {
        let index = usize::try_from(index).unwrap_or(usize::MAX);
        let Some((next, after)) = with_state(|s| s.pane_mention_pick(&session, index)) else {
            return SharedString::new();
        };
        match after {
            After::None => {}
            After::Effect(effect) => run(effect),
            After::Attach(label, item) => crate::grid_layout::attach_context(&session, label, item),
            After::Agent(agent) => crate::bridge::send(Command::SetStickyAgent {
                session: session.to_string(),
                agent,
            }),
        }
        sv(&next)
    });
}
