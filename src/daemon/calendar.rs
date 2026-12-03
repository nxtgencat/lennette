//! Optional calendar lookup: the event happening now that has a Meet, Teams or Zoom link names the
//! session. Read-only through the user's own `gog` login; a missing or logged-out `gog` is a quiet no-op.
//! Event titles are never logged.

use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

const LINKS: [&str; 4] = [
    "meet.google.com",
    "teams.microsoft.com",
    "teams.live.com",
    "zoom.us",
];
/// How far either side of now the lookup reaches.
const WINDOW_MS: i64 = 10 * 60_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub title: String,
    pub start: i64,
    pub end: i64,
    pub calendar_id: String,
    pub event_id: String,
    /// Names for the glossary; never logged and not written to `calendar.json`.
    pub attendees: Vec<String>,
    /// `recurringEventId`: shared by every occurrence of a recurring invite; empty for one-offs.
    pub recurring_id: String,
    /// Another linked event with a different id overlaps this one, so its recurrence is not trusted.
    pub ambiguous: bool,
}

impl Event {
    /// On now, or starting within the lookup window.
    pub fn current(&self, now: i64) -> bool {
        self.end > now && self.start <= now + WINDOW_MS
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// RFC 3339 with an offset (or Z) to epoch milliseconds.
fn parse_time(s: &str) -> Option<i64> {
    let (date, rest) = s.split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, mo, da) = (d.next()??, d.next()??, d.next()??);
    let split = rest.find(['Z', '+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(split);
    let mut t = clock.split(':');
    let h = t.next()?.parse::<i64>().ok()?;
    let mi = t.next()?.parse::<i64>().ok()?;
    let sec = t.next().map_or(Some(0.0), |p| p.parse::<f64>().ok())?;
    let offset = match zone.as_bytes().first() {
        Some(b'+') | Some(b'-') => {
            let (hh, mm) = zone[1..].split_once(':')?;
            let v = hh.parse::<i64>().ok()? * 60 + mm.parse::<i64>().ok()?;
            if zone.starts_with('-') { -v } else { v }
        }
        _ => 0,
    };
    let secs = days_from_civil(y, mo, da) * 86_400 + h * 3600 + mi * 60 - offset * 60;
    Some(secs * 1000 + (sec * 1000.0) as i64)
}

/// Epoch milliseconds as RFC 3339 UTC, for `gog --from/--to`.
fn format_time(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let s = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

fn moment(v: &Value) -> Option<i64> {
    parse_time(v.as_str().or_else(|| v["dateTime"].as_str())?)
}

/// Whether an event carries a call link; only such events name a meeting.
fn linked(e: &Value) -> bool {
    let text = [
        &e["hangoutLink"],
        &e["location"],
        &e["description"],
        &e["conferenceData"],
    ]
    .map(|v| v.to_string())
    .join(" ");
    LINKS.iter().any(|l| text.contains(l))
}

/// Start time and recurrence of each linked event, the same events `pick` considers.
/// `None` when the output is not an event list, so a bad answer is never taken for "no events".
pub fn starts(json: &str) -> Option<Vec<(i64, String)>> {
    let root: Value = serde_json::from_str(json).ok()?;
    if !(root.is_array() || root["events"].is_array() || root["items"].is_array()) {
        return None;
    }
    let list = events(&root)
        .iter()
        .filter(|e| linked(e))
        .filter_map(|e| {
            Some((
                moment(&e["start"])?,
                e["recurringEventId"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            ))
        })
        .collect();
    Some(list)
}

fn events(root: &Value) -> &[Value] {
    root.as_array()
        .or_else(|| root["events"].as_array())
        .or_else(|| root["items"].as_array())
        .map(Vec::as_slice)
        .unwrap_or_default()
}

pub fn infer(starts: &[(i64, String)], started_at_ms: i64) -> Option<String> {
    let mut matches = starts
        .iter()
        .filter(|(t, _)| t.abs_diff(started_at_ms) <= WINDOW_MS as u64);
    let (_, id) = matches.next()?;
    (!id.is_empty() && matches.next().is_none()).then(|| id.clone())
}

pub fn meeting_start(time: &str) -> Option<i64> {
    parse_time(&time.replace(' ', "T"))
}

/// The timed event with a conference link that is on now, else the next one starting within the
/// window. Back to back, the next one wins once the current one ends within 2 minutes.
/// All-day events never count.
/// Every linked event's span, whatever `pick` shows: a signal is any of them overlapping a recording.
pub fn spans(json: &str) -> Vec<(i64, i64)> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    events(&root)
        .iter()
        .filter(|e| linked(e))
        .filter_map(|e| Some((moment(&e["start"])?, moment(&e["end"])?)))
        .collect()
}

pub fn pick(json: &str, now: i64) -> Option<Event> {
    let root: Value = serde_json::from_str(json).ok()?;
    // Every linked event on now, titled or not: any of them overlapping the pick makes it ambiguous.
    let linked_now: Vec<(i64, i64, &str)> = events(&root)
        .iter()
        .filter(|e| linked(e))
        .filter_map(|e| {
            let (start, end) = (moment(&e["start"])?, moment(&e["end"])?);
            (end > now && start <= now + WINDOW_MS)
                .then(|| (start, end, e["id"].as_str().unwrap_or_default()))
        })
        .collect();
    let all: Vec<Event> = events(&root)
        .iter()
        .filter_map(|e| {
            let (start, end) = (moment(&e["start"])?, moment(&e["end"])?);
            let is_linked = linked(e);
            let title = e["summary"].as_str()?.trim();
            let e = Event {
                title: title.chars().take(120).collect(),
                start,
                end,
                calendar_id: ["calendarId", "CalendarID"]
                    .iter()
                    .find_map(|k| e[*k].as_str())
                    .unwrap_or_default()
                    .to_string(),
                event_id: e["id"].as_str().unwrap_or_default().to_string(),
                recurring_id: e["recurringEventId"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                ..Default::default()
            };
            (is_linked && !title.is_empty() && e.current(now)).then_some(e)
        })
        .collect();
    let next = all.iter().filter(|e| e.start > now).min_by_key(|e| e.start);
    let cur = all
        .iter()
        .filter(|e| e.start <= now)
        .max_by_key(|e| e.start);
    let mut picked = match (cur, next) {
        (Some(c), Some(n)) if c.end - now <= 2 * 60_000 => Some(n),
        (Some(c), _) => Some(c),
        (None, n) => n,
    }
    .cloned()?;
    picked.ambiguous = linked_now.iter().any(|&(start, end, id)| {
        start < picked.end && picked.start < end && (id != picked.event_id || start != picked.start)
    });
    Some(picked)
}

/// `gog calendar events` stdout for now ± 10 minutes, or None when `gog` is missing, logged out or slow.
pub async fn fetch(program: &str, now: i64) -> Option<String> {
    fetch_events(program, now - WINDOW_MS, now + WINDOW_MS, true).await
}

pub async fn fetch_range(program: &str, from_ms: i64, to_ms: i64) -> Option<String> {
    fetch_events(program, from_ms, to_ms, true).await
}

async fn fetch_events(program: &str, from: i64, to: i64, all_pages: bool) -> Option<String> {
    let mut command = tokio::process::Command::new(program);
    command.args(["--readonly", "--no-input", "calendar", "events", "--all"]);
    if all_pages {
        command.arg("--all-pages");
    }
    let out = tokio::time::timeout(
        Duration::from_secs(if all_pages { 30 } else { 15 }),
        command
            .args([
                "--json",
                "--results-only",
                "--from",
                &format_time(from),
                "--to",
                &format_time(to),
            ])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8(out.stdout).ok())?
}

/// Copy the held attendees when `next` is the same event; true when a raw fetch is still needed.
pub fn carry(held: Option<&Event>, next: &mut Event) -> bool {
    match held {
        Some(h) if !next.event_id.is_empty() && h.event_id == next.event_id => {
            next.attendees.clone_from(&h.attendees);
            false
        }
        _ => !next.event_id.is_empty() && !next.calendar_id.is_empty(),
    }
}

/// `gog calendar raw` stdout for one event, or None on any failure.
pub async fn fetch_raw(program: &str, calendar_id: &str, event_id: &str) -> Option<String> {
    let out = tokio::time::timeout(
        Duration::from_secs(15),
        tokio::process::Command::new(program)
            .args(["--readonly", "--no-input", "calendar", "raw"])
            .args([calendar_id, event_id])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8(out.stdout).ok())?
}

fn title_case(part: &str) -> String {
    let mut c = part.chars();
    c.next().map_or_else(String::new, |f| {
        f.to_uppercase()
            .chain(c.flat_map(char::to_lowercase))
            .collect()
    })
}

/// Glossary names from a raw event: display names, else a letters-only email local part. Skips
/// the user and rooms; at most 30 names of 60 characters, with `<`, `>` and line breaks removed.
pub fn attendees(raw_json: &str) -> Vec<String> {
    let Ok(root) = serde_json::from_str::<Value>(raw_json) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for a in root["attendees"].as_array().into_iter().flatten() {
        if a["self"].as_bool() == Some(true) || a["resource"].as_bool() == Some(true) {
            continue;
        }
        let shown = a["displayName"].as_str().unwrap_or_default();
        let name = if shown.trim().is_empty() {
            let local = a["email"].as_str().and_then(|m| m.split('@').next());
            let parts: Vec<&str> = local.unwrap_or_default().split(['.', '_']).collect();
            if parts
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(char::is_alphabetic))
            {
                parts
                    .iter()
                    .map(|p| title_case(p))
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                continue;
            }
        } else {
            shown.to_string()
        };
        let name: String = name
            .chars()
            .filter(|c| !matches!(c, '<' | '>' | '\r' | '\n'))
            .take(60)
            .collect();
        let name = name.trim().to_string();
        if !name.is_empty() {
            names.push(name);
        }
        if names.len() == 30 {
            break;
        }
    }
    names
}

/// `calendar.json` (0600) in the daemon's runtime directory, for meeting-mode to use as a confirmer.
pub fn write(dir: &Path, event: Option<&Event>, now: i64) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let body = json!({
        "event": event.map(|e| json!({"title": e.title, "start": e.start, "end": e.end})),
        "updated": now,
    });
    let tmp = dir.join("calendar.json.tmp");
    let done = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(body.to_string().as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, dir.join("calendar.json")));
    if done.is_err() {
        tracing::warn!("could not write calendar.json");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../tests/fixtures/gog-events.json");

    #[test]
    fn an_untitled_overlapping_call_still_makes_the_pick_ambiguous() {
        let json = json!([
            {"id": "a", "summary": "Daily standup", "recurringEventId": "rec-a",
             "start": {"dateTime": "2026-10-27T16:00:00+01:00"}, "end": {"dateTime": "2026-10-27T16:15:00+01:00"},
             "hangoutLink": "https://meet.google.com/abc-defg-hij"},
            {"id": "b", "start": {"dateTime": "2026-10-27T16:05:00+01:00"}, "end": {"dateTime": "2026-10-27T16:30:00+01:00"},
             "hangoutLink": "https://meet.google.com/klm-nopq-rst"}
        ])
        .to_string();
        let e = pick(&json, parse_time("2026-10-27T16:06:00+01:00").unwrap()).unwrap();
        assert_eq!((e.recurring_id.as_str(), e.ambiguous), ("rec-a", true));
    }

    #[test]
    fn output_that_is_not_an_event_list_is_none() {
        assert_eq!(starts("not json"), None);
        assert_eq!(starts(r#"{"error":"auth"}"#), None);
        assert_eq!(starts("[]"), Some(Vec::new()));
    }

    #[test]
    fn inference_counts_only_linked_events() {
        // A recurring copy without a call link starts at the same time; only the linked one counts.
        let json = json!([
            {"start": {"dateTime": "2026-10-27T16:00:00+01:00"}, "recurringEventId": "rec-linked",
             "hangoutLink": "https://meet.google.com/abc-defg-hij"},
            {"start": {"dateTime": "2026-10-27T16:00:00+01:00"}, "recurringEventId": "rec-copy"}
        ])
        .to_string();
        let at = parse_time("2026-10-27T16:03:00+01:00").unwrap();
        assert_eq!(
            infer(&starts(&json).unwrap(), at).as_deref(),
            Some("rec-linked")
        );
    }

    #[test]
    fn inference_requires_one_recurring_start_in_either_order() {
        let r = (600_000, "orbit-r".to_string());
        let single = (0, String::new());
        assert_eq!(
            infer(std::slice::from_ref(&r), 0).as_deref(),
            Some("orbit-r")
        );
        assert_eq!(infer(std::slice::from_ref(&r), -1), None);
        assert_eq!(infer(std::slice::from_ref(&single), 0), None);
        assert_eq!(infer(&[single.clone(), r.clone()], 0), None);
        assert_eq!(infer(&[r, single], 0), None);
    }

    #[test]
    fn times_round_trip() {
        let t = parse_time("2026-10-27T10:00:00+01:00").unwrap();
        assert_eq!(format_time(t), "2026-10-27T09:00:00Z");
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
    }

    #[test]
    fn picks_the_linked_timed_event_now() {
        let now = parse_time("2026-10-27T10:05:00+01:00").unwrap();
        let e = pick(FIXTURE, now).unwrap();
        assert_eq!(e.title, "Sprint planning");
        // Lunch has no link, the all-day Zoom event is not timed.
        assert!(pick(FIXTURE, parse_time("2026-10-27T11:45:00+01:00").unwrap()).is_none());
        assert!(pick("not json", now).is_none());
    }

    #[test]
    fn back_to_back_events_hand_over_near_the_end() {
        let ev = |t: &str, a: i64, b: i64| {
            let f = |m: i64| format_time(m * 60_000).replace('Z', "+00:00");
            json!({"summary": t, "hangoutLink": "https://meet.google.com/x",
                   "start": {"dateTime": f(a)}, "end": {"dateTime": f(b)}})
        };
        let list = json!([ev("Second", 30, 60), ev("First", 0, 30)]).to_string();
        let m = 60_000;
        assert_eq!(pick(&list, 10 * m).unwrap().title, "First");
        assert_eq!(pick(&list, 29 * m).unwrap().title, "Second");
        assert_eq!(pick(&list, -5 * m).unwrap().title, "First");
    }

    #[test]
    fn pick_keeps_the_recurrence_and_flags_an_overlap() {
        let at = |t: &str| parse_time(&format!("2026-10-27T{t}:00+01:00")).unwrap();
        let standup = pick(FIXTURE, at("16:05")).unwrap();
        assert_eq!(
            (standup.recurring_id.as_str(), standup.ambiguous),
            ("rec-standup", false)
        );
        // Another linked call overlaps the review, so its recurrence is not trusted.
        let review = pick(FIXTURE, at("17:05")).unwrap();
        assert_eq!(
            (review.recurring_id.as_str(), review.ambiguous),
            ("rec-review", true)
        );
        let one_off = pick(FIXTURE, at("10:05")).unwrap();
        assert_eq!(
            (one_off.recurring_id.as_str(), one_off.ambiguous),
            ("", false)
        );
    }

    #[test]
    fn pick_keeps_the_ids_under_both_key_spellings() {
        let now = parse_time("2026-10-27T14:05:00+01:00").unwrap();
        let e = pick(FIXTURE, now).unwrap();
        assert_eq!(
            (e.calendar_id.as_str(), e.event_id.as_str()),
            ("team@example.com", "d4")
        );
        let lower = FIXTURE.replace("CalendarID", "calendarId");
        assert_eq!(pick(&lower, now).unwrap().calendar_id, "team@example.com");
        // no ids: the title is still picked
        let now = parse_time("2026-10-27T10:05:00+01:00").unwrap();
        let e = pick(FIXTURE, now).unwrap();
        assert_eq!(e.title, "Sprint planning");
        assert_eq!(e.calendar_id, "");
    }

    #[test]
    fn attendee_names_follow_the_rules() {
        let long = "x".repeat(80);
        let raw = json!({"attendees": [
            {"email": "me@example.com", "displayName": "Me Myself", "self": true},
            {"email": "room@example.com", "displayName": "Room 4", "resource": true},
            {"email": "kiran.rao@example.com"},
            {"email": "ann_lee@example.com"},
            {"email": "dev42@example.com"},
            {"email": "a..b@example.com"},
            {"email": "x@example.com", "displayName": "Ann <Lee>\nJr"},
            {"email": "y@example.com", "displayName": long},
        ]})
        .to_string();
        let names = attendees(&raw);
        let capped = "x".repeat(60);
        assert_eq!(
            names,
            ["Kiran Rao", "Ann Lee", "Ann LeeJr", capped.as_str()]
        );
        let many = json!({"attendees": (0..40).map(|i| json!({"displayName": format!("P{i}")})).collect::<Vec<_>>()});
        assert_eq!(attendees(&many.to_string()).len(), 30);
        assert!(attendees("nope").is_empty());
    }

    #[test]
    fn carry_fetches_once_per_event() {
        let ev = |id: &str, who: &[&str]| Event {
            title: "t".into(),
            start: 0,
            end: 1,
            calendar_id: "c".into(),
            event_id: id.into(),
            attendees: who.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let held = ev("a", &["Kiran Rao"]);
        let mut same = ev("a", &[]);
        assert!(!carry(Some(&held), &mut same));
        assert_eq!(same.attendees, ["Kiran Rao"]);
        let mut other = ev("b", &[]);
        assert!(carry(Some(&held), &mut other));
        assert!(other.attendees.is_empty());
        assert!(carry(None, &mut other));
    }

    #[tokio::test]
    async fn a_missing_gog_raw_is_none() {
        assert!(fetch_raw("/nonexistent/gog", "c", "e").await.is_none());
    }

    #[tokio::test]
    async fn a_missing_gog_is_a_quiet_none() {
        assert!(fetch("/nonexistent/gog", 0).await.is_none());
    }

    #[test]
    fn the_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("nm-cal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write(&dir, None, 1);
        let m = std::fs::metadata(dir.join("calendar.json")).unwrap();
        assert_eq!(m.permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
