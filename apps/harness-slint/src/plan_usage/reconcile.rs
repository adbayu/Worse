//! Reconciles live plan-usage readings against the hub's persisted `Exhausted` quota state.
//!
//! 修复：切换账号或额度提前恢复后，SQLite 里旧的 `agent_quota` 仍停留在 `exhausted` 直到 `resets_at`。
//! 每次启动和手动刷新读取真实额度后，若实测各窗口均未达 100%，自动清除过期的限额标记。

use std::collections::HashSet;

use super::Fetched;
use crate::agy_usage::AGY_ID;
use crate::plan_view::AGY_ACCOUNT;

/// Threshold below which a usage window is considered available (not at 100% limit).
const UNDER_LIMIT: f32 = 99.5;

/// Returns the hub agent IDs currently marked `Exhausted` whose fresh live usage is under limit.
pub(super) fn stale_exhausted(
    rows: &[Fetched],
    active_agy: &HashSet<String>,
    exhausted: &HashSet<String>,
) -> Vec<String> {
    if exhausted.is_empty() {
        return Vec::new();
    }
    let mut clear = Vec::new();
    for row in rows {
        if !is_live_and_available(row) {
            continue;
        }
        let mut candidates = Vec::new();
        if let Some(slot) = row
            .id
            .strip_prefix(AGY_ID)
            .and_then(|r| r.strip_prefix(':'))
        {
            candidates.push(format!("{AGY_ACCOUNT}{slot}"));
            if active_agy.contains(slot) {
                candidates.push(AGY_ID.to_owned());
            }
        } else {
            candidates.push(row.id.clone());
        }
        for id in candidates {
            if exhausted.contains(&id) && !clear.contains(&id) {
                clear.push(id);
            }
        }
    }
    clear
}

fn is_live_and_available(row: &Fetched) -> bool {
    if !row.error.is_empty() {
        return false;
    }
    if row.id == AGY_ID || row.id.starts_with(&format!("{AGY_ID}:")) {
        return !row.summary.contains("(as of ")
            && !row.bars.is_empty()
            && row.bars.iter().all(|(_, used, _)| *used < UNDER_LIMIT);
    }
    let has_window = row.five.is_some() || row.week.is_some();
    let under =
        |slot: &Option<(f32, String)>| slot.as_ref().map_or(true, |(pct, _)| *pct < UNDER_LIMIT);
    has_window && under(&row.five) && under(&row.week) && under(&row.opus)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str) -> Fetched {
        Fetched {
            id: id.into(),
            account_id: None,
            label: id.into(),
            plan: String::new(),
            email: String::new(),
            error: String::new(),
            five: None,
            week: None,
            opus: None,
            reset_count: None,
            reset_eligible: false,
            labels: Default::default(),
            summary: String::new(),
            bars: Vec::new(),
        }
    }

    #[test]
    fn clears_exhausted_claude_and_codex_when_live_usage_is_under_limit() {
        let mut claude = row("claude-code");
        claude.five = Some((12.0, "4h".into()));
        claude.week = Some((30.0, "6d".into()));

        let mut still_hit = row("claude-account-main");
        still_hit.five = Some((100.0, "2h".into()));
        still_hit.week = Some((40.0, "5d".into()));

        let mut errored = row("codex");
        errored.error = "Network error".into();
        errored.five = Some((0.0, String::new()));

        let exhausted = HashSet::from([
            "claude-code".into(),
            "claude-account-main".into(),
            "codex".into(),
        ]);
        let clear = stale_exhausted(&[claude, still_hit, errored], &HashSet::new(), &exhausted);
        assert_eq!(clear, vec!["claude-code".to_owned()]);
    }

    #[test]
    fn agy_clears_active_and_slot_only_from_fresh_bars() {
        let mut fresh = row("agy:work");
        fresh.bars = vec![("Gemini".into(), 20.0, "4h".into())];
        fresh.summary = "Gemini 20%".into();

        let mut cached = row("agy:backup");
        cached.bars = vec![("Gemini".into(), 0.0, String::new())];
        cached.summary = "Gemini 0% (as of 5m ago)".into();

        let active = HashSet::from(["work".into()]);
        let exhausted = HashSet::from([
            "agy".into(),
            "agy-account-work".into(),
            "agy-account-backup".into(),
        ]);
        let clear = stale_exhausted(&[fresh, cached], &active, &exhausted);
        assert_eq!(clear, vec!["agy-account-work".to_owned(), "agy".to_owned()]);
    }
}
