use super::*;

const ENFORCED: Settings = Settings {
    threshold: 0.8,
    observe: false,
};
const OBSERVING: Settings = Settings {
    threshold: 0.8,
    observe: true,
};

fn scored(score: f64) -> String {
    format!(
        r#"{{"score": {score}, "decision": "pass", "threshold": 0.8, "provider": "p", "model": "m", "latency_ms": 12, "reasons": ["r1", "r2"], "extra": {{"k": 1}}}}"#
    )
}

fn outcome(
    settings: Settings,
    stdout: &str,
    required: bool,
) -> (Decision, Severity, &'static str, String) {
    match judge(settings, Some(0), stdout, required) {
        Verdict::Scored {
            decision,
            severity,
            rule,
            message,
        } => (decision, severity, rule, message),
        Verdict::NoScore(why) => panic!("no score: {why}"),
    }
}

#[test]
fn a_score_at_or_above_the_threshold_holds() {
    assert_eq!(decide(ENFORCED, 0.79), Decision::Pass);
    assert_eq!(decide(ENFORCED, 0.8), Decision::Hold);
    assert_eq!(decide(ENFORCED, 0.81), Decision::Hold);
    let edge = Settings {
        threshold: 0.0,
        observe: false,
    };
    assert_eq!(decide(edge, 0.0), Decision::Hold);
}

#[test]
fn an_enforced_hold_is_an_error_only_where_the_class_requires_system_1() {
    let (decision, severity, rule, _) = outcome(ENFORCED, &scored(0.8), true);
    assert_eq!(
        (decision, severity, rule),
        (Decision::Hold, Severity::Error, HOLD)
    );
    let (_, severity, rule, _) = outcome(ENFORCED, &scored(0.9), false);
    assert_eq!((severity, rule), (Severity::Warning, HOLD));
    let (decision, severity, rule, _) = outcome(ENFORCED, &scored(0.79), true);
    assert_eq!(
        (decision, severity, rule),
        (Decision::Pass, Severity::Info, PASS)
    );
}

#[test]
fn observe_mode_never_blocks_and_reports_the_would_be_decision() {
    for (score, would) in [(0.1, "pass"), (0.8, "hold"), (1.0, "hold")] {
        for required in [true, false] {
            let (_, severity, rule, message) = outcome(OBSERVING, &scored(score), required);
            assert_eq!((severity, rule), (Severity::Info, OBSERVED));
            assert!(message.contains(&format!("score {score}")), "{message}");
            assert!(message.contains("threshold 0.8"), "{message}");
            assert!(message.contains(&format!("would be {would}")), "{message}");
            assert!(message.contains("provider p, model m"), "{message}");
        }
    }
    let (_, _, _, message) = outcome(OBSERVING, &scored(0.9), false);
    assert!(message.contains("the scorer said pass"), "{message}");
    assert!(message.contains("reasons: r1; r2"), "{message}");
}

#[test]
fn the_parser_needs_only_a_score_and_ignores_extra_keys() {
    let score = parse(r#"{"score": 0.5, "model": 3, "new": true}"#).unwrap();
    assert_eq!(score.score, 0.5);
    assert_eq!(score.model, None);
    assert!(score.reasons.is_empty());
    let full = parse(&scored(0.25)).unwrap();
    assert_eq!(full.provider.as_deref(), Some("p"));
    assert_eq!(full.latency_ms, Some(12));
    assert_eq!(full.threshold, Some(0.8));
}

#[test]
fn a_scorer_that_cannot_score_gives_no_verdict() {
    let bad = [
        (Some(2), scored(0.1)),
        (Some(1), scored(0.1)),
        (None, scored(0.1)),
        (Some(0), "not json".to_string()),
        (Some(0), "[0.5]".to_string()),
        (Some(0), r#"{"decision": "hold"}"#.to_string()),
        (Some(0), r#"{"score": 1.5}"#.to_string()),
        (Some(0), r#"{"score": "0.5"}"#.to_string()),
        (Some(0), String::new()),
    ];
    for (code, stdout) in bad {
        assert!(
            matches!(judge(OBSERVING, code, &stdout, true), Verdict::NoScore(_)),
            "{code:?} {stdout}"
        );
    }
    assert_eq!(no_score_severity(OBSERVING, true), Severity::Warning);
    assert_eq!(no_score_severity(ENFORCED, false), Severity::Warning);
    assert_eq!(no_score_severity(ENFORCED, true), Severity::Error);
}
