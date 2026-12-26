//! Bounded, typed assertion warning records from the generated runtime.
use serde::Deserialize;
use std::collections::BTreeSet;

const WARNING: &str = "SIMPYLINK:ASSERTION_WARNING ";
const OMITTED: &str = "SIMPYLINK:ASSERTION_WARNING_OMITTED ";
const MAX_WARNINGS: usize = 256;

/// First failure of one enabled warning-mode assertion.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssertionWarning {
    /// Block SID in the model.
    pub sid: u32,
    /// Accepted simulation time of the first failure.
    pub time: f64,
    /// Sanitized, bounded block name.
    pub name: String,
}

impl AssertionWarning {
    /// Human-readable diagnostic without quoting arbitrary process output.
    pub fn message(&self) -> String {
        format!("Assertion {} (SID {}) failed at t={:?} (first failure; later failures of this block suppressed)",self.name,self.sid,self.time)
    }
}

/// First failures from one run, with additional unique blocks omitted by the runtime.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AssertionWarningReport {
    /// At most 256 warning records.
    pub warnings: Vec<AssertionWarning>,
    /// Number of additional assertion warnings omitted.
    pub omitted: u32,
}

impl AssertionWarningReport {
    /// Total reported number of blocks with warnings (including omitted records).
    pub fn count(&self) -> u32 {
        (self.warnings.len() as u32).saturating_add(self.omitted)
    }

    /// Human-readable summary for the output log.
    pub fn omitted_message(&self) -> Option<String> {
        (self.omitted > 0)
            .then(|| format!("{} additional assertion warnings omitted", self.omitted))
    }
}

enum WarningRecord {
    First(AssertionWarning),
    Omitted(u32),
}

fn parse_warning_record(line: &str) -> Option<WarningRecord> {
    if let Some(raw) = line.strip_prefix(WARNING) {
        if raw.len() > 2048 {
            return None;
        }
        let w: AssertionWarning = serde_json::from_str(raw).ok()?;
        if w.sid == 0
            || !w.time.is_finite()
            || w.name.is_empty()
            || w.name.chars().count() > 121
            || w.name
                .chars()
                .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}')
        {
            return None;
        }
        Some(WarningRecord::First(w))
    } else {
        let raw = line.strip_prefix(OMITTED)?;
        if raw.is_empty() || !raw.as_bytes().iter().all(u8::is_ascii_digit) {
            return None;
        }
        let count: u32 = raw.parse().ok()?;
        (count > 0).then_some(WarningRecord::Omitted(count))
    }
}

/// True only for valid typed warning records. Malformed markers are ordinary stderr.
pub fn is_assertion_warning_marker(line: &str) -> bool {
    parse_warning_record(line).is_some()
}

/// True for stderr that should be displayed verbatim by the GUI.
/// Other runtime protocol lines remain hidden, but malformed assertion markers
/// are not discarded as successfully parsed diagnostics.
pub fn display_stderr_line(line: &str) -> bool {
    if line.starts_with(WARNING.trim_end()) || line.starts_with(OMITTED.trim_end()) {
        !is_assertion_warning_marker(line)
    } else {
        !line.starts_with("SIMPYLINK:")
    }
}

/// Parse only well-formed typed warning records from captured stderr.
pub fn assertion_warnings(stderr: &[String]) -> AssertionWarningReport {
    let mut report = AssertionWarningReport::default();
    let mut seen = BTreeSet::new();
    let mut overflow = 0u32;
    for line in stderr {
        match parse_warning_record(line) {
            Some(WarningRecord::First(w)) if seen.insert(w.sid) => {
                if report.warnings.len() < MAX_WARNINGS {
                    report.warnings.push(w);
                } else {
                    overflow = overflow.saturating_add(1);
                }
            }
            Some(WarningRecord::Omitted(count)) => report.omitted = report.omitted.max(count),
            _ => {}
        }
    }
    report.omitted = report.omitted.saturating_add(overflow);
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_record_validation_and_dedup() {
        let lines = [
            "ordinary stderr",
            "other SIMPYLINK:ASSERTION_WARNING {\"sid\":2,\"time\":0,\"name\":\"not a marker\"}",
            "SIMPYLINK:ASSERTION_WARNING {\"sid\":2,\"time\":0,\"name\":\"first\"}",
            "SIMPYLINK:ASSERTION_WARNING {\"sid\":2,\"time\":1,\"name\":\"later\"}",
            "SIMPYLINK:ASSERTION_WARNING {\"sid\":3,\"time\":1e999,\"name\":\"invalid\"}",
            "SIMPYLINK:ASSERTION_WARNING {\"sid\":0,\"time\":0,\"name\":\"invalid\"}",
            "SIMPYLINK:ASSERTION_WARNING {\"sid\":4,\"time\":0,\"name\":\"bad\\nname\"}",
            "SIMPYLINK:ASSERTION_WARNING {\"sid\":5,\"time\":0,\"name\":\"x\",\"extra\":1}",
            "SIMPYLINK:ASSERTION_WARNING_OMITTED invalid",
        ]
        .map(str::to_owned);
        let report = assertion_warnings(&lines);
        assert_eq!(report.count(), 1);
        assert_eq!(report.warnings[0].name, "first");
        for (i, line) in lines.iter().enumerate() {
            assert_eq!(
                is_assertion_warning_marker(line),
                matches!(i, 2 | 3),
                "{line}"
            );
            assert_eq!(display_stderr_line(line), !matches!(i, 2 | 3), "{line}");
        }
        assert!(!display_stderr_line("SIMPYLINK:ERROR primary"));
        for line in [
            "SIMPYLINK:ASSERTION_WARNING",
            "SIMPYLINK:ASSERTION_WARNING_OMITTED",
        ] {
            assert!(display_stderr_line(line));
            assert!(!is_assertion_warning_marker(line));
        }
        assert!(is_assertion_warning_marker(
            "SIMPYLINK:ASSERTION_WARNING_OMITTED 1"
        ));
        assert!(!is_assertion_warning_marker(
            "SIMPYLINK:ASSERTION_WARNING_OMITTED +1"
        ));
        assert!(!is_assertion_warning_marker(
            "SIMPYLINK:ASSERTION_WARNING_OMITTED 0"
        ));
    }

    #[test]
    fn bounded_records_preserve_omission_count() {
        let mut lines = (1..=257)
            .map(|sid| format!("{WARNING}{{\"sid\":{sid},\"time\":0,\"name\":\"x\"}}"))
            .collect::<Vec<_>>();
        lines.push(format!("{OMITTED}2"));
        let report = assertion_warnings(&lines);
        assert_eq!(report.warnings.len(), 256);
        assert_eq!(report.omitted, 3);
        assert_eq!(report.count(), 259);
    }
}
