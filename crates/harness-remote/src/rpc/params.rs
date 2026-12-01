//! Parameter objects of the RPC methods that take plain arguments.

use serde::Deserialize;

/// Parameters of the scalar-signature methods. Every field also accepts its `snake_case` spelling, so
/// a client may send either `sessionId` (matching the serde convention of the API types) or
/// `session_id`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SessionOnly {
    #[serde(alias = "session_id")]
    pub(super) session_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TurnRef {
    #[serde(alias = "session_id")]
    pub(super) session_id: String,
    #[serde(alias = "turn_id")]
    pub(super) turn_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Permission {
    #[serde(alias = "session_id")]
    pub(super) session_id: String,
    #[serde(rename = "requestId", alias = "request_id")]
    pub(super) request: String,
    #[serde(rename = "optionId", alias = "option_id")]
    pub(super) option: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AgentChange {
    #[serde(alias = "session_id")]
    pub(super) session_id: String,
    pub(super) agent: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ModeChange {
    #[serde(alias = "session_id")]
    pub(super) session_id: String,
    #[serde(alias = "mode_id")]
    pub(super) mode_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MachineChange {
    #[serde(alias = "session_id")]
    pub(super) session_id: String,
    pub(super) on: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConfigChange {
    #[serde(alias = "session_id")]
    pub(super) session_id: String,
    #[serde(alias = "config_id")]
    pub(super) config_id: String,
    pub(super) value: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ModelChange {
    #[serde(alias = "session_id")]
    pub(super) session_id: String,
    #[serde(alias = "model_id")]
    pub(super) model_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Rename {
    #[serde(alias = "session_id")]
    pub(super) session_id: String,
    pub(super) title: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pinned {
    #[serde(alias = "session_ids")]
    pub(super) session_ids: Vec<String>,
    pub(super) pinned: bool,
}
