//! Mechanical digests of folded ranges, written when the context overflowed before the model folded it.

use std::fmt::Write as _;

use serde_json::Value;

use super::{clip, role};
use crate::llm;

const AUTO_SUMMARY_CHARS: usize = 6_000;
const DIGEST_CHARS: usize = 3_000;

pub(super) fn join_capped(old: &str, new: &str) -> String {
    let joined = format!("{old}\n{new}");
    let count = joined.chars().count();
    if count <= AUTO_SUMMARY_CHARS {
        return joined;
    }
    let tail: String = joined.chars().skip(count - AUTO_SUMMARY_CHARS).collect();
    format!("(older digest lines dropped; context_search still finds them)\n{tail}")
}

/// Mechanical summary of a range, used when the context overflowed before the model folded it.
pub fn digest(messages: &[Value]) -> String {
    let mut out = String::from(
        "(automatic digest written by Harness when the context filled up; context_search or \
         context_decompress recover the full messages)",
    );
    let mut omitted = 0usize;
    for message in messages {
        let content = llm::content_text(message.get("content")).unwrap_or_default();
        let mut lines = Vec::new();
        match role(message) {
            "user" => lines.push(format!("User: {}", clip(&content, 400))),
            "assistant" => {
                if !content.trim().is_empty() {
                    lines.push(format!("Assistant: {}", clip(&content, 400)));
                }
                for call in message
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    lines.push(format!(
                        "  called {}({})",
                        call["function"]["name"].as_str().unwrap_or_default(),
                        clip(
                            call["function"]["arguments"].as_str().unwrap_or_default(),
                            160
                        )
                    ));
                }
            }
            "tool" => lines.push(format!("    result: {}", clip(&content, 200))),
            _ => {}
        }
        for line in lines {
            if out.len() + line.len() + 1 > DIGEST_CHARS {
                omitted += 1;
            } else {
                out.push('\n');
                out.push_str(&line);
            }
        }
    }
    if omitted > 0 {
        let _ = write!(out, "\n… {omitted} more lines omitted");
    }
    out
}
