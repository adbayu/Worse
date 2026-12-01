//! The one-time probe of whether a provider passes the `system` message to the model.

use std::time::Duration;

use serde_json::{json, Value};

use crate::Agent;

/// Asks the provider whether it passes the `system` message to the model: the code word lives only in the
/// system message, so a model that never saw it cannot repeat it. `None` when the probe itself failed.
pub async fn probe_system_role(agent: &Agent) -> Option<bool> {
    let provider = &agent.provider;
    let word: String = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .filter(char::is_ascii_alphabetic)
        .take(6)
        .collect::<String>()
        .to_ascii_uppercase();
    let word = format!("HX{word}");
    let mut body = json!({
        "model": provider.model,
        "messages": [
            {"role": "system", "content": format!("The code word is {word}. When asked for the code word, reply with it and nothing else.")},
            {"role": "user", "content": "What is the code word?"}
        ],
        "stream": false
    });
    // Thinking models spend part of the budget on reasoning before the answer.
    body["max_tokens"] = json!(2048);
    let mut request = agent
        .http
        .post(format!("{}/chat/completions", provider.base_url))
        .timeout(Duration::from_secs(90))
        .json(&body);
    if !provider.api_key.is_empty() {
        request = request.bearer_auth(&provider.api_key);
    }
    let response = request.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let value: Value = response.json().await.ok()?;
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)?;
    if content.trim().is_empty() {
        return None;
    }
    Some(content.to_ascii_uppercase().contains(&word))
}
