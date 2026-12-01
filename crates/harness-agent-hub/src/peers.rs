//! Sibling top-level sessions in one workspace (phase-9-parity.md §9.8.1, extended from subagents to peers):
//! which sessions are running a turn right now, and the messages they leave for each other with
//! `message_peer`. Owned by [`crate::delegate_coord::Coordination`]; turn start/end is reported by the session
//! actor, messages by `delegate_server`.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Mutex;

use harness_config::{prompt, render, PromptId};
use harness_core_api::{AgentId, SessionId, TurnId};

use crate::delegate_coord::Claim;
use crate::hub::HubCtx;
use crate::store::SessionRow;

/// Longest message one session can leave for another.
pub(crate) const MAX_MESSAGE_CHARS: usize = 4_000;
/// Unread messages kept per session (oldest dropped first).
const MAX_INBOX: usize = 50;

/// A top-level session that is running a turn.
#[derive(Debug, Clone)]
pub(crate) struct Peer {
    pub(crate) session: SessionId,
    pub(crate) workspace: String,
    pub(crate) title: String,
    pub(crate) agent: AgentId,
    turn: TurnId,
}

/// One message from another session.
#[derive(Debug, Clone)]
pub(crate) struct PeerMessage {
    pub(crate) from: SessionId,
    pub(crate) title: String,
    pub(crate) agent: String,
    pub(crate) text: String,
}

#[derive(Default)]
pub(crate) struct Peers {
    running: Mutex<HashMap<SessionId, Peer>>,
    inbox: Mutex<HashMap<SessionId, Vec<PeerMessage>>>,
}

impl Peers {
    /// `row` started (or retried) `turn`.
    pub(crate) fn started(&self, row: &SessionRow, agent: &AgentId, turn: &TurnId) {
        if let Ok(mut running) = self.running.lock() {
            running.insert(
                row.id.clone(),
                Peer {
                    session: row.id.clone(),
                    workspace: row.workspace_key.clone(),
                    title: row.title.clone(),
                    agent: agent.clone(),
                    turn: turn.clone(),
                },
            );
        }
    }

    /// `turn` of `session` ended; a later turn that already started is kept.
    pub(crate) fn ended(&self, session: &SessionId, turn: &TurnId) {
        if let Ok(mut running) = self.running.lock() {
            if running.get(session).is_some_and(|p| &p.turn == turn) {
                running.remove(session);
            }
        }
    }

    /// The session was archived or deleted.
    pub(crate) fn forget(&self, session: &SessionId) {
        if let Ok(mut running) = self.running.lock() {
            running.remove(session);
        }
        if let Ok(mut inbox) = self.inbox.lock() {
            inbox.remove(session);
        }
    }

    /// Running sessions in `workspace` other than `me`, oldest id first (stable output).
    pub(crate) fn others(&self, workspace: &str, me: &SessionId) -> Vec<Peer> {
        let mut out: Vec<Peer> = self
            .running
            .lock()
            .map(|r| {
                r.values()
                    .filter(|p| p.workspace == workspace && &p.session != me)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by(|a, b| a.session.as_str().cmp(b.session.as_str()));
        out
    }

    pub(crate) fn post(&self, to: &SessionId, message: PeerMessage) {
        if let Ok(mut inbox) = self.inbox.lock() {
            let list = inbox.entry(to.clone()).or_default();
            list.push(message);
            let extra = list.len().saturating_sub(MAX_INBOX);
            list.drain(..extra);
        }
    }

    /// Takes the unread messages of `session`.
    pub(crate) fn take(&self, session: &SessionId) -> Vec<PeerMessage> {
        self.inbox
            .lock()
            .ok()
            .and_then(|mut inbox| inbox.remove(session))
            .unwrap_or_default()
    }
}

/// Whether `session` is a top-level chat (not a subagent and not the inbox router).
pub(crate) fn is_top_level(ctx: &HubCtx, session: &SessionId) -> bool {
    !ctx.subagents.is_child(session) && !ctx.routers.is_router(session)
}

/// Text blocks for the prompt of `turn`: the peer notice when sibling sessions run in the same workspace, and
/// the unread messages they left. Also records the turn as running. Empty for subagents and routers, and when
/// the delegate tools are not attached.
pub(crate) fn prompt_blocks(
    ctx: &HubCtx,
    row: &SessionRow,
    agent: &AgentId,
    turn: &TurnId,
) -> Vec<String> {
    if !is_top_level(ctx, &row.id) || ctx.subagents.endpoint.get().is_none() {
        return Vec::new();
    }
    let peers = &ctx.subagents.coord.peers;
    peers.started(row, agent, turn);
    let mut blocks = Vec::new();
    let others = peers.others(&row.workspace_key, &row.id);
    if !others.is_empty() {
        let claims = ctx.subagents.coord.claims_in(&row.workspace_key);
        blocks.push(notice(&others, &claims, |a| ctx.display_name(a)));
    }
    let unread = peers.take(&row.id);
    if !unread.is_empty() {
        blocks.push(messages_block(&unread));
    }
    blocks
}

/// The peer notice (prompt `peer-sessions.md`).
pub(crate) fn notice(
    peers: &[Peer],
    claims: &[Claim],
    name: impl Fn(&AgentId) -> String,
) -> String {
    let mut list = String::new();
    for p in peers {
        let _ = writeln!(
            list,
            "- \"{}\" ({}, session {})",
            p.title,
            name(&p.agent),
            p.session
        );
    }
    let mut held = String::new();
    for c in claims {
        let path = if c.path.is_empty() {
            "(whole workspace)"
        } else {
            &c.path
        };
        let note = if c.note.is_empty() {
            String::new()
        } else {
            format!(": {}", c.note)
        };
        let _ = writeln!(
            held,
            "- {path} — \"{}\" (session {}){note}",
            c.title, c.holder
        );
    }
    if held.is_empty() {
        held.push_str("(none)\n");
    }
    render(
        &prompt(PromptId::PeerSessions),
        &[("peers", list.trim_end()), ("claims", held.trim_end())],
    )
}

/// Unread peer messages (prompt `peer-messages.md`).
pub(crate) fn messages_block(messages: &[PeerMessage]) -> String {
    let mut list = String::new();
    for m in messages {
        let _ = writeln!(
            list,
            "- From \"{}\" ({}, session {}): {}",
            m.title, m.agent, m.from, m.text
        );
    }
    render(
        &prompt(PromptId::PeerMessages),
        &[("messages", list.trim_end())],
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn row(id: &str, workspace: &str) -> SessionRow {
        SessionRow {
            id: SessionId::new(id),
            title: format!("chat {id}"),
            workspace_path: workspace.into(),
            workspace_key: workspace.into(),
            active_agent: AgentId::new("claude-code"),
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn peers_are_other_running_sessions_of_the_same_workspace() {
        let peers = Peers::default();
        let agent = AgentId::new("claude-code");
        let (t1, t2, t3) = (TurnId::new("t1"), TurnId::new("t2"), TurnId::new("t3"));
        peers.started(&row("a", "w"), &agent, &t1);
        peers.started(&row("b", "w"), &agent, &t2);
        peers.started(&row("c", "other"), &agent, &t3);
        let ids = |list: Vec<Peer>| -> Vec<String> {
            list.iter().map(|p| p.session.as_str().to_owned()).collect()
        };
        assert_eq!(ids(peers.others("w", &SessionId::new("a"))), ["b"]);
        // 旧轮次结束不能把同一会话里已开始的新轮次清掉。
        peers.ended(&SessionId::new("b"), &TurnId::new("old"));
        assert_eq!(ids(peers.others("w", &SessionId::new("a"))), ["b"]);
        peers.ended(&SessionId::new("b"), &t2);
        assert!(peers.others("w", &SessionId::new("a")).is_empty());
        peers.forget(&SessionId::new("a"));
        assert!(peers.others("w", &SessionId::new("x")).is_empty());
    }

    #[test]
    fn inbox_is_taken_once_and_bounded() {
        let peers = Peers::default();
        let to = SessionId::new("b");
        for i in 0..(MAX_INBOX + 3) {
            peers.post(
                &to,
                PeerMessage {
                    from: SessionId::new("a"),
                    title: "A".into(),
                    agent: "Claude Code".into(),
                    text: format!("m{i}"),
                },
            );
        }
        let taken = peers.take(&to);
        assert_eq!(taken.len(), MAX_INBOX);
        assert_eq!(taken[0].text, "m3");
        assert!(peers.take(&to).is_empty());
    }

    #[test]
    fn notice_names_peers_and_claims() {
        let peer = Peer {
            session: SessionId::new("s2"),
            workspace: "w".into(),
            title: "Fix login".into(),
            agent: AgentId::new("codex"),
            turn: TurnId::new("t"),
        };
        let claim = Claim {
            workspace: "w".into(),
            path: "src/auth.rs".into(),
            holder: SessionId::new("s2"),
            title: "Fix login".into(),
            agent: AgentId::new("codex"),
            note: "token refresh".into(),
        };
        let text = notice(&[peer], &[claim], |_| "Codex".into());
        assert!(text.contains("- \"Fix login\" (Codex, session s2)"));
        assert!(text.contains("- src/auth.rs — \"Fix login\" (session s2): token refresh"));
        assert!(text.contains("claim_paths") && text.contains("message_peer"));
        assert!(!text.contains("{peers}") && !text.contains("{claims}"));
        let empty = notice(&[], &[], |_| String::new());
        assert!(empty.contains("(none)"));
        let messages = messages_block(&[PeerMessage {
            from: SessionId::new("s2"),
            title: "Fix login".into(),
            agent: "Codex".into(),
            text: "editing src/auth.rs".into(),
        }]);
        assert!(messages.contains("- From \"Fix login\" (Codex, session s2): editing src/auth.rs"));
    }
}
