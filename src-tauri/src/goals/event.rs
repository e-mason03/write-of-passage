//! Lines of the per-device event log (Phase 4 spec §2.3) and the goal model (§3).

use super::periods::Period;
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub v: u32,
    pub id: String,
    pub ts: String,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Editor,
    External,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Editor => "editor",
            Source::External => "external",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Body {
    Words {
        date: String,
        tz: String,
        doc: String,
        project: String,
        added: u32,
        removed: u32,
        source: Source,
    },
    ManualWords {
        date: String,
        tz: String,
        project: String,
        delta: i64,
        #[serde(default)]
        note: String,
        /// "Don't count this paste": the words come off what was added, so
        /// gross goals and the writing streak drop them too.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        paste: bool,
    },
    ManualPublication {
        date: String,
        tz: String,
        project: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        note: String,
        #[serde(default)]
        attempt_id: Option<String>,
    },
    GoalSet {
        goal: Goal,
    },
    GoalDeleted {
        goal_id: String,
    },
    Revoke {
        event_id: String,
    },
    /// Written by Phases 5 and 6 (Phase 5 §8). Only the fields goals use.
    Publication {
        date: String,
        project: String,
        #[serde(default)]
        status: String,
        #[serde(default)]
        remote_status: Option<String>,
        #[serde(default)]
        target_id: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        url: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Metric {
    Words,
    Pages,
    Publications,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CountMode {
    #[default]
    Net,
    Gross,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Scope {
    All,
    Project { project_id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetChange {
    pub from_date: String,
    pub target: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    pub id: String,
    pub metric: Metric,
    pub period: Period,
    /// The first target; later ones are in `target_changes`.
    pub target: f64,
    pub scope: Scope,
    #[serde(default)]
    pub count_mode: CountMode,
    #[serde(default)]
    pub target_changes: Vec<TargetChange>,
    pub created: String,
    #[serde(default)]
    pub archived: Option<String>,
}

impl Goal {
    /// The target in force for a period starting on `start` (spec §4.3).
    pub fn target_for(&self, start: &str) -> f64 {
        self.target_changes
            .iter()
            .filter(|c| c.from_date.as_str() <= start)
            .max_by(|a, b| a.from_date.cmp(&b.from_date))
            .map_or(self.target, |c| c.target)
    }

    /// Sets the target from the period starting `from` on, keeping earlier ones.
    pub fn change_target(&mut self, from: &str, target: f64) {
        if (self.target_for(from) - target).abs() < f64::EPSILON {
            return;
        }
        self.target_changes.retain(|c| c.from_date.as_str() < from);
        self.target_changes.push(TargetChange {
            from_date: from.to_string(),
            target,
        });
    }
}

/// Why a log line wasn't used.
#[derive(Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// Not JSON, or a known type with bad fields: a crash mid-write, or damage.
    Corrupt,
    /// A type or version from a newer app.
    Unknown,
}

const KNOWN: [&str; 7] = [
    "words",
    "manual_words",
    "manual_publication",
    "goal_set",
    "goal_deleted",
    "revoke",
    "publication",
];

pub fn parse_line(line: &str) -> Result<Event, Unreadable> {
    // The usual case first; working out why a line failed costs a second parse.
    if let Ok(e) = serde_json::from_str::<Event>(line)
        && e.v <= VERSION
    {
        return Ok(e);
    }
    let value: serde_json::Value = serde_json::from_str(line).map_err(|_| Unreadable::Corrupt)?;
    let ty = value.get("type").and_then(|t| t.as_str());
    let v = value.get("v").and_then(|v| v.as_u64());
    match (ty, v) {
        (Some(t), Some(v)) if KNOWN.contains(&t) && v <= u64::from(VERSION) => {
            serde_json::from_value(value).map_err(|_| Unreadable::Corrupt)
        }
        (Some(_), Some(_)) => Err(Unreadable::Unknown),
        _ => Err(Unreadable::Corrupt),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spec_examples_parse() {
        let e = parse_line(r#"{"v":1,"id":"5d2c","type":"words","ts":"2026-11-27T22:41:07Z","date":"2026-11-27","tz":"America/Chicago","doc":"7c1e","project":"a19f","added":143,"removed":12,"source":"editor"}"#).unwrap();
        assert!(matches!(
            e.body,
            Body::Words {
                added: 143,
                removed: 12,
                source: Source::Editor,
                ..
            }
        ));
        let e = parse_line(r#"{"v":1,"id":"x","type":"manual_words","ts":"t","date":"2026-11-27","tz":"UTC","project":"a19f","delta":-200,"note":"Pasted research notes by mistake"}"#).unwrap();
        assert!(matches!(e.body, Body::ManualWords { delta: -200, .. }));
        let e = parse_line(r#"{"v":1,"id":"x","type":"goal_set","ts":"t","goal":{"id":"g","metric":"words","period":"week","target":2000,"scope":{"kind":"project","project_id":"a19f"},"count_mode":"net","target_changes":[],"created":"2026-11-27T22:00:00Z","archived":null}}"#).unwrap();
        let Body::GoalSet { goal } = e.body else {
            panic!()
        };
        assert_eq!(
            goal.scope,
            Scope::Project {
                project_id: "a19f".into()
            }
        );
    }

    #[test]
    fn a_round_trip_keeps_every_field() {
        let e = Event {
            v: 1,
            id: "i".into(),
            ts: "2026-11-27T22:41:07Z".into(),
            body: Body::ManualPublication {
                date: "2026-11-27".into(),
                tz: "UTC".into(),
                project: "p".into(),
                title: "On Walking".into(),
                url: Some("https://example.com".into()),
                note: String::new(),
                attempt_id: None,
            },
        };
        let line = serde_json::to_string(&e).unwrap();
        assert!(line.contains(r#""type":"manual_publication""#), "{line}");
        assert_eq!(parse_line(&line).unwrap(), e);
    }

    #[test]
    fn damaged_and_unknown_lines_are_told_apart() {
        assert_eq!(
            parse_line(r#"{"v":1,"id":"x","type":"wor"#),
            Err(Unreadable::Corrupt)
        );
        assert_eq!(
            parse_line(r#"{"v":1,"id":"x","type":"words","ts":"t"}"#),
            Err(Unreadable::Corrupt)
        );
        assert_eq!(
            parse_line(r#"{"v":1,"id":"x","type":"heatmap","ts":"t"}"#),
            Err(Unreadable::Unknown)
        );
        assert_eq!(
            parse_line(r#"{"v":2,"id":"x","type":"words","ts":"t"}"#),
            Err(Unreadable::Unknown)
        );
    }

    #[test]
    fn targets_change_from_a_date_on() {
        let mut g: Goal = serde_json::from_value(serde_json::json!({
            "id": "g", "metric": "words", "period": "week", "target": 2000,
            "scope": {"kind": "all"}, "created": "2026-11-01T00:00:00Z"
        }))
        .unwrap();
        g.change_target("2026-12-07", 2500.0);
        assert_eq!(g.target_for("2026-11-30"), 2000.0);
        assert_eq!(g.target_for("2026-12-07"), 2500.0);
        assert_eq!(g.target_for("2027-01-04"), 2500.0);
        // A second change in the same period replaces the first.
        g.change_target("2026-12-07", 3000.0);
        assert_eq!(g.target_changes.len(), 1);
        assert_eq!(g.target_for("2026-12-07"), 3000.0);
        // Setting the target it already has adds nothing.
        g.change_target("2026-12-14", 3000.0);
        assert_eq!(g.target_changes.len(), 1);
    }
}
