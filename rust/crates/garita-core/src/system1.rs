//! A System 1 check: a decision model's score judged against a declared threshold (RFC-3 §4).

use serde_json::Value;

use crate::report::Severity;

/// The exit code a scorer gives when it cannot score the change.
pub const CANNOT_RUN: i32 = 2;
pub const OBSERVED: &str = "system1/observed";
pub const HOLD: &str = "system1/hold";
pub const PASS: &str = "system1/pass";

/// A System 1 check's settings, as `.garita/config.yaml` declares them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// In `0..=1`; a score at or above it holds the change.
    pub threshold: f64,
    /// Reports the would-be decision and never blocks.
    pub observe: bool,
}

// The parser admits only finite thresholds in 0..=1, so equality is total.
impl Eq for Settings {}

/// What a scorer printed: one JSON object on stdout.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub score: f64,
    pub decision: Option<String>,
    pub threshold: Option<f64>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub latency_ms: Option<u64>,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Pass,
    Hold,
}

impl Decision {
    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Pass => "pass",
            Decision::Hold => "hold",
        }
    }
}

/// The finding a score gives, or why the scorer gave none.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Scored {
        decision: Decision,
        severity: Severity,
        rule: &'static str,
        message: String,
    },
    NoScore(String),
}

/// Reads a scorer's stdout: one JSON object with a numeric `score` in `0..=1`; other keys are
/// read when they have the expected type and ignored otherwise.
pub fn parse(stdout: &str) -> Result<Score, String> {
    let value: Value = serde_json::from_str(stdout.trim())
        .map_err(|e| format!("its output is not one JSON object: {e}"))?;
    let Value::Object(map) = value else {
        return Err("its output is JSON but not an object".to_string());
    };
    let score = map
        .get("score")
        .ok_or("its output has no `score`")?
        .as_f64()
        .filter(|s| (0.0..=1.0).contains(s))
        .ok_or("its `score` is not a number from 0 to 1")?;
    let text = |key: &str| map.get(key).and_then(Value::as_str).map(str::to_string);
    Ok(Score {
        score,
        decision: text("decision"),
        threshold: map.get("threshold").and_then(Value::as_f64),
        provider: text("provider"),
        model: text("model"),
        latency_ms: map.get("latency_ms").and_then(Value::as_u64),
        reasons: map
            .get("reasons")
            .and_then(Value::as_array)
            .map(|r| {
                r.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// The decision the declared threshold gives: garita's own, whatever the scorer printed.
pub fn decide(settings: Settings, score: f64) -> Decision {
    if score >= settings.threshold {
        Decision::Hold
    } else {
        Decision::Pass
    }
}

/// Judges one run of a scorer. `required` is whether the change's class requires and enforces
/// System 1, so a hold blocks; elsewhere a hold is capped at `warning` (RFC-3 §4).
pub fn judge(settings: Settings, exit_code: Option<i32>, stdout: &str, required: bool) -> Verdict {
    match exit_code {
        Some(0) => {}
        Some(CANNOT_RUN) => {
            return Verdict::NoScore(format!(
                "exited {CANNOT_RUN}: it could not score the change"
            ));
        }
        Some(code) => {
            return Verdict::NoScore(format!("exited {code}, which is not a scorer's exit code"));
        }
        None => return Verdict::NoScore("gave no exit code".to_string()),
    }
    let score = match parse(stdout) {
        Ok(score) => score,
        Err(why) => return Verdict::NoScore(why),
    };
    let decision = decide(settings, score.score);
    let (severity, rule) = match (settings.observe, decision) {
        (true, _) => (Severity::Info, OBSERVED),
        (false, Decision::Pass) => (Severity::Info, PASS),
        (false, Decision::Hold) if required => (Severity::Error, HOLD),
        (false, Decision::Hold) => (Severity::Warning, HOLD),
    };
    Verdict::Scored {
        decision,
        severity,
        rule,
        message: message(settings, &score, decision),
    }
}

/// The severity of a scorer that gave no score: a failure only where it blocks (RFC-3 §3).
pub fn no_score_severity(settings: Settings, required: bool) -> Severity {
    if required && !settings.observe {
        Severity::Error
    } else {
        Severity::Warning
    }
}

fn message(settings: Settings, score: &Score, decision: Decision) -> String {
    let mode = if settings.observe {
        "observed"
    } else {
        "enforced"
    };
    let would = if settings.observe { "would be" } else { "is" };
    let mut text = format!(
        "score {} against threshold {} ({mode}): the decision {would} {}; provider {}, model {}",
        score.score,
        settings.threshold,
        decision.as_str(),
        score.provider.as_deref().unwrap_or("unstated"),
        score.model.as_deref().unwrap_or("unstated"),
    );
    if let Some(said) = score
        .decision
        .as_deref()
        .filter(|d| *d != decision.as_str())
    {
        text.push_str(&format!("; the scorer said {said}"));
    }
    if let Some(ms) = score.latency_ms {
        text.push_str(&format!("; latency {ms} ms"));
    }
    if !score.reasons.is_empty() {
        text.push_str(&format!("; reasons: {}", score.reasons.join("; ")));
    }
    text
}

#[cfg(test)]
mod tests;
