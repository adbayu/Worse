//! Keeps Codex orchestrator sessions on Harness-managed Orchestra delegation.

use harness_agent_config::AgentKind;
use harness_core_api::{AgentId, Orchestra, SessionId};

use crate::hub::HubCtx;

const HINT: &str = "<harness-subagents>\n\
When the user asks to spawn, use or deploy subagents, delegate work, split work across agents, or work in parallel, use the Harness `harness-delegate` MCP tools. Call `list_agents`, then `delegate` with a complete task and an agent id from that list.\n\
Do not use Codex's built-in subagent or `spawn_agent` tools for this: they create Codex-native children outside the user's Harness Orchestra. If `harness-delegate` or `delegate` is unavailable or returns an error, report that exact error; do not silently do the delegated task yourself.\n\
</harness-subagents>";

/// Identifies whether `agent` is a Codex agent: any id with the Codex error dialect or the Codex kind.
pub(crate) fn is_codex(ctx: &HubCtx, agent: &AgentId) -> bool {
    // 修复：原先按字面 id "codex" 判断，其他 id 的 Codex agent（如额外账号）被漏掉；改按 dialect/kind 识别。
    ctx.specs
        .get(agent)
        .is_some_and(|spec| spec.dialect == crate::agents::ErrorDialect::Codex)
        || ctx.config.agent_kinds.get(agent) == Some(&AgentKind::Codex)
}

/// Adds explicit Harness delegation instructions to Codex orchestrator prompts.
pub(crate) async fn hint(
    ctx: &HubCtx,
    agent: &AgentId,
    session: &SessionId,
) -> Option<&'static str> {
    if !is_codex(ctx, agent)
        || ctx.subagents.endpoint.get().is_none()
        || ctx.subagents.is_child(session)
        || ctx.routers.is_router(session)
    {
        return None;
    }

    let raw = ctx
        .store
        .run(|c| crate::store::get_setting(c, "orchestra"))
        .await
        .ok()
        .flatten()?;
    let orchestra = serde_json::from_str::<Orchestra>(&raw).ok()?;
    orchestra
        .orchestrator()
        .is_some_and(|node| &node.agent == agent)
        .then_some(HINT)
}
