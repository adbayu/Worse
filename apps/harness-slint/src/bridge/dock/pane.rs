//! Sticky Harness modes (Deep research, PRD, Code mode) of extra chats: the same per-session sets the main dock
//! uses (`DockState`), read and toggled for a session that is not the open one (`bridge/panes/options.rs`).

use super::pickers::{mode_name, Modes};
use super::{
    agy_agent, chosen_name, code_mode_item, option_rows, toggle_session, ContextItem, ModelRc,
    OptionRow, SessionId, UiState,
};

/// Modes that are on for an extra chat's session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct PaneModes {
    pub research: bool,
    pub prd: bool,
    pub code: bool,
    /// The session's agent can run Code mode (not agy).
    pub code_supported: bool,
}

/// Mode picker text of an extra chat (same as the main composer's).
pub fn pane_mode_name(
    modes: &[(String, String)],
    mode: Option<&str>,
    machine: bool,
    on: PaneModes,
) -> String {
    let label = if machine {
        "Machine".to_owned()
    } else {
        chosen_name(modes, mode)
    };
    mode_name(
        &label,
        Modes {
            research: on.research,
            prd: on.prd,
            code: on.code,
        },
    )
}

/// Name of the chosen entry of a picker list (`chosen_name` of the main dock).
pub fn pane_chosen(list: &[(String, String)], value: Option<&str>) -> String {
    chosen_name(list, value)
}

/// Picker rows (an entry without a name shows its id), as in the main dock.
pub fn pane_rows(list: &[(String, String)]) -> ModelRc<OptionRow> {
    option_rows(list)
}

/// agy lists effort inside its model names, so its pickers hide Effort (as in the main dock).
pub fn pane_agy(agent: &str) -> bool {
    agy_agent(agent)
}

impl UiState {
    /// Modes of `session` for its extra chat; `agent` is the session's sticky agent.
    pub(crate) fn pane_modes(&self, session: &str, agent: &str) -> PaneModes {
        let state = &self.dock_state;
        PaneModes {
            research: state.research.contains(session),
            prd: state.prd.contains(session),
            code: state.code_mode.contains(session),
            code_supported: !agy_agent(agent),
        }
    }

    /// Toggles a Harness mode ("harness:research" / "harness:prd" / "harness:codemode") of `session`; false
    /// when `id` is not one of them.
    pub(crate) fn toggle_pane_mode(&mut self, session: &SessionId, id: &str) -> bool {
        let set = match id {
            "harness:research" => &mut self.dock_state.research,
            "harness:prd" => &mut self.dock_state.prd,
            "harness:codemode" => &mut self.dock_state.code_mode,
            _ => return false,
        };
        toggle_session(set, session);
        true
    }

    /// Context items of `session`'s modes for a message sent from its extra chat (like `add_modes`).
    pub(crate) fn pane_mode_context(
        &self,
        session: &str,
        agent: &str,
        context: &mut Vec<ContextItem>,
    ) {
        let on = self.pane_modes(session, agent);
        if on.research && !context.contains(&ContextItem::Research) {
            context.push(ContextItem::Research);
        }
        if on.prd && !context.contains(&ContextItem::Prd) {
            context.push(ContextItem::Prd);
        }
        if let Some(item) = code_mode_item(on.code, agy_agent(agent)) {
            if !context.contains(&item) {
                context.push(item);
            }
        }
    }
}
