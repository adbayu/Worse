//! `message_peer` and the peer part of `claim_paths` / `release_paths` results: top-level sessions that work
//! in the same workspace at the same time (fork or second chat) tell each other what they change.

use super::{json, store, Arc, Hub, SessionId, Value};
use crate::peers::{is_top_level, PeerMessage, MAX_MESSAGE_CHARS};

/// `message_peer`: leaves `text` for one session of the caller's workspace (`session`) or for every running one.
/// The receiver gets it in its next delegate tool result or at the start of its next turn.
pub(super) async fn message(
    hub: &Arc<Hub>,
    caller: &store::SessionRow,
    args: &Value,
) -> Result<Value, String> {
    let text: String = args["text"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(MAX_MESSAGE_CHARS)
        .collect();
    if text.is_empty() {
        return Err("text is required".into());
    }
    let peers = &hub.ctx.subagents.coord.peers;
    let targets: Vec<SessionId> = match args["session"].as_str().map(str::trim) {
        Some(id) if !id.is_empty() => {
            let target = SessionId::new(id);
            let lookup = target.clone();
            let row = hub
                .ctx
                .store
                .run(move |c| store::load_session(c, &lookup))
                .await
                .map_err(|e| e.to_string())?;
            let same = row.is_some_and(|r| r.workspace_key == caller.workspace_key);
            if !same || target == caller.id || !is_top_level(&hub.ctx, &target) {
                return Err(format!(
                    "{id} is not another top-level session in this project folder"
                ));
            }
            vec![target]
        }
        _ => peers
            .others(&caller.workspace_key, &caller.id)
            .into_iter()
            .map(|p| p.session)
            .collect(),
    };
    if targets.is_empty() {
        return Err("no other session is running in this project folder right now".into());
    }
    let agent = hub.ctx.display_name(&caller.active_agent);
    for target in &targets {
        peers.post(
            target,
            PeerMessage {
                from: caller.id.clone(),
                title: caller.title.clone(),
                agent: agent.clone(),
                text: text.clone(),
            },
        );
    }
    Ok(annotate(hub, caller, json!({"delivered": targets})))
}

/// Adds the running peer sessions and the caller's unread peer messages to a delegate result (top-level only).
pub(super) fn annotate(hub: &Arc<Hub>, caller: &store::SessionRow, mut result: Value) -> Value {
    if !is_top_level(&hub.ctx, &caller.id) || !result.is_object() {
        return result;
    }
    let peers = &hub.ctx.subagents.coord.peers;
    result["peers"] = peers
        .others(&caller.workspace_key, &caller.id)
        .iter()
        .map(|p| {
            json!({"sessionId": p.session, "title": p.title, "agent": hub.ctx.display_name(&p.agent)})
        })
        .collect();
    result["peerMessages"] = peers
        .take(&caller.id)
        .iter()
        .map(|m| json!({"sessionId": m.from, "title": m.title, "agent": m.agent, "text": m.text}))
        .collect();
    result
}
