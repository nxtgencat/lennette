use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use regex::{Regex, RegexBuilder};

use crate::db::profiles::{WatchRule, WatchSeverity};

#[derive(Default)]
pub(super) struct Watch {
    pub(super) key: (String, String),
    rules: Vec<Compiled>,
    last: HashMap<usize, Instant>,
}

struct Compiled {
    words: Option<Regex>,
    pattern: Option<Regex>,
    alert: Alert,
}

#[derive(Clone)]
pub(super) struct Alert {
    pub(super) severity: WatchSeverity,
    pub(super) message: String,
    pub(super) suggestion: Option<String>,
}

impl Compiled {
    fn new(rule: WatchRule) -> Option<Self> {
        let pattern = rule
            .pattern
            .as_deref()
            .map(|pattern| {
                RegexBuilder::new(pattern)
                    .case_insensitive(true)
                    .size_limit(1 << 20)
                    .build()
            })
            .transpose()
            .ok()?;
        let words = rule
            .words
            .iter()
            .map(|word| word.trim())
            .filter(|word| !word.is_empty())
            .map(regex::escape)
            .collect::<Vec<_>>()
            .join("|");
        let words = if words.is_empty() {
            None
        } else {
            // Check the neighboring characters even when a literal ends in punctuation.
            RegexBuilder::new(&format!(r"\b{{start-half}}(?:{words})\b{{end-half}}"))
                .case_insensitive(true)
                .build()
                .ok()
        };
        Some(Self {
            words,
            pattern,
            alert: Alert {
                severity: rule.severity,
                message: rule.message,
                suggestion: rule.suggestion,
            },
        })
    }
}

impl Watch {
    pub(super) fn new(key: (String, String)) -> Self {
        let rules = serde_json::from_str::<Vec<WatchRule>>(&key.1)
            .unwrap_or_default()
            .into_iter()
            .filter_map(Compiled::new)
            .collect();
        Self {
            key,
            rules,
            last: HashMap::new(),
        }
    }

    pub(super) fn check(&mut self, text: &str, now: Instant) -> Vec<Alert> {
        let mut alerts = Vec::new();
        for (index, rule) in self.rules.iter().enumerate() {
            if self
                .last
                .get(&index)
                .is_some_and(|last| now.duration_since(*last) < Duration::from_secs(30))
            {
                continue;
            }
            if rule
                .words
                .as_ref()
                .is_some_and(|words| words.is_match(text))
                || rule
                    .pattern
                    .as_ref()
                    .is_some_and(|pattern| pattern.is_match(text))
            {
                self.last.insert(index, now);
                alerts.push(rule.alert.clone());
            }
        }
        alerts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(words: &[&str], pattern: Option<&str>) -> WatchRule {
        WatchRule {
            words: words.iter().map(|word| (*word).to_owned()).collect(),
            pattern: pattern.map(str::to_owned),
            severity: WatchSeverity::Warning,
            message: "Check the signal".into(),
            suggestion: None,
        }
    }

    fn watch(rules: &[WatchRule]) -> Watch {
        Watch::new(("fixture".into(), serde_json::to_string(rules).unwrap()))
    }

    #[test]
    fn watch_words_match_whole_and_ignore_case() {
        let mut watch = watch(&[rule(&["comet"], None)]);
        let now = Instant::now();
        assert!(watch.check("Cometary dust", now).is_empty());
        assert_eq!(watch.check("A COMET, a comet!", now).len(), 1);
    }

    #[test]
    fn watch_pattern_matches_case_insensitively() {
        let mut watch = watch(&[rule(&["moon"], Some(r"relay-[0-9]+"))]);
        assert_eq!(
            watch.check("The RELAY-17 is ready.", Instant::now()).len(),
            1
        );
    }

    #[test]
    fn watch_cooldown_is_per_rule_and_ends_at_thirty_seconds() {
        let mut watch = watch(&[rule(&["comet"], None), rule(&["moon"], None)]);
        let now = Instant::now();
        assert_eq!(watch.check("comet", now).len(), 1);
        assert_eq!(
            watch
                .check("comet and moon", now + Duration::from_secs(29))
                .len(),
            1
        );
        assert_eq!(
            watch
                .check("comet and moon", now + Duration::from_secs(30))
                .len(),
            1
        );
        assert!(
            watch
                .check("comet and moon", now + Duration::from_secs(31))
                .is_empty()
        );
    }

    #[test]
    fn watch_invalid_pattern_skips_its_entire_rule() {
        let mut watch = watch(&[rule(&["comet"], Some("(")), rule(&["moon"], None)]);
        let now = Instant::now();
        assert!(watch.check("comet", now).is_empty());
        assert_eq!(watch.check("moon", now).len(), 1);
    }
}
