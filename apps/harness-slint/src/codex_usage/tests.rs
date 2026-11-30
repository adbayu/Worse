use super::row;
use serde_json::json;

#[test]
fn expired_usage_window_reads_empty() {
    let data = json!({
        "rateLimits": {
            "primary": { "usedPercent": 100, "windowDurationMins": 300, "resetsAt": 1 },
            "secondary": { "usedPercent": 25, "windowDurationMins": 10_080 }
        }
    });
    let result = row(&data, None);
    assert_eq!(result.five, Some((0.0, String::new())));
    assert_eq!(
        result.bars,
        vec![
            ("5-hour".into(), 0.0, String::new()),
            ("Weekly".into(), 25.0, String::new())
        ]
    );
    assert_eq!(result.error, "");
}

#[test]
fn expired_window_keeps_duration_label() {
    // Primary has no duration; the expired secondary is explicitly 5-hour, so primary is Weekly.
    let data = json!({
        "rateLimits": {
            "primary": { "usedPercent": 20 },
            "secondary": { "usedPercent": 100, "windowDurationMins": 300, "resetsAt": 1 }
        }
    });
    let result = row(&data, None);
    assert_eq!(result.five, Some((0.0, String::new())));
    assert_eq!(result.week.map(|(used, _)| used), Some(20.0));
}

#[test]
fn duration_metadata_wins_over_window_position() {
    for (primary, secondary, expected) in [
        (Some(300), Some(10_080), (Some(20.0), Some(80.0))),
        (Some(10_080), Some(300), (Some(80.0), Some(20.0))),
        (Some(10_080), None, (Some(80.0), Some(20.0))),
        (None, Some(300), (Some(80.0), Some(20.0))),
        (None, None, (Some(20.0), Some(80.0))),
        (Some(60), Some(300), (Some(80.0), None)),
        (Some(60), None, (None, Some(80.0))),
        (Some(300), Some(300), (Some(20.0), None)),
    ] {
        let result = row(
            &json!({
                "rateLimits": {
                    "primary": { "usedPercent": 20, "windowDurationMins": primary },
                    "secondary": { "usedPercent": 80, "windowDurationMins": secondary }
                }
            }),
            None,
        );
        assert_eq!(
            result.bars.len(),
            usize::from(expected.0.is_some()) + usize::from(expected.1.is_some())
        );
        assert_eq!(
            (
                result.five.map(|(used, _)| used),
                result.week.map(|(used, _)| used)
            ),
            expected,
            "primary duration {primary:?}, secondary duration {secondary:?}",
        );
    }
}

#[test]
fn reset_request_requires_account_but_no_local_usage_threshold() {
    let data = json!({
        "rateLimits": { "primary": { "usedPercent": 5 } },
        "rateLimitResetCredits": { "availableCount": 1 }
    });
    assert!(!row(&data, None).reset_eligible);
    assert!(row(&data, Some("test-account".into())).reset_eligible);
}
