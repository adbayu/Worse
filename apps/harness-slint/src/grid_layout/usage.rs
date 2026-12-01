//! Usage ring of an extra chat widget: its own session's context window and its agent's plan limits (the main
//! composer's ring reads the main chat's from `ChatUi`).
//!
//! 修复：额外聊天里的用量弹窗（上下文窗口、当前会话、额度）一直显示主聊天的数据；现在按这个组件的会话和 agent 计算。

use slint::{ModelRc, SharedString, VecModel};

use super::State;
use crate::ui::PaneUsage;

pub(super) fn of(s: &State, show: &crate::bridge::PaneShow) -> PaneUsage {
    let (used, size) = show.usage;
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let ratio = if size == 0 {
        0.0
    } else {
        (used as f64 / size as f64).clamp(0.0, 1.0) as f32
    };
    let window = s.window.as_ref().and_then(slint::Weak::upgrade);
    let (active, current) = match window {
        Some(window) if !show.sticky.is_empty() => {
            crate::plan_view::rows_for(&window, &show.sticky)
        }
        _ => (Vec::new(), Vec::new()),
    };
    PaneUsage {
        known: size > 0,
        ratio,
        text: SharedString::from(format!("{} / {}", tokens(used), tokens(size))),
        plan_active: ModelRc::new(VecModel::from(active)),
        plan_current: ModelRc::new(VecModel::from(current)),
    }
}

/// Same short form as the main ring (`bridge/turns/parts.rs` `tokens`).
fn tokens(n: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let value = n as f64;
    if n >= 1_000_000 {
        format!("{:.1}M", value / 1_000_000.0)
    } else if n >= 1000 {
        format!("{:.1}k", value / 1000.0)
    } else {
        n.to_string()
    }
}
