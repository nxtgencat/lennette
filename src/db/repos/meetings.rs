use crate::{
    core::settings::MeetingMode,
    db::{DbError, Result},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, PartialEq)]
pub struct Recap {
    pub content: String,
    pub status: String,
    pub error: String,
    pub updated_at: String,
    /// Input cutoff for the saved content, or None when coverage is unknown.
    pub read_at: Option<String>,
}
impl Recap {
    pub fn has_content(&self) -> bool {
        !self.content.trim().is_empty()
    }
}
pub fn recap(c: &Connection, id: &str) -> Result<Option<Recap>> {
    Ok(c.query_row(
        "SELECT content,status,error,updated_at,read_at FROM meeting_recaps WHERE meeting_id=?1",
        [id],
        |r| {
            Ok(Recap {
                content: r.get(0)?,
                status: r.get(1)?,
                error: r.get(2)?,
                updated_at: r.get(3)?,
                read_at: r.get(4)?,
            })
        },
    )
    .optional()?)
}

pub fn interrupt_pending_recaps(c: &Connection) -> Result<()> {
    c.execute(
        "UPDATE meeting_recaps SET status='interrupted',error='' WHERE status='pending'",
        [],
    )?;
    Ok(())
}
pub fn begin_recap(c: &Connection, id: &str) -> Result<String> {
    let cutoff = c.query_row("SELECT strftime('%Y-%m-%d %H:%M:%f','now')", [], |r| {
        r.get(0)
    })?;
    c.execute(
        "INSERT INTO meeting_recaps(meeting_id) VALUES(?1)
         ON CONFLICT(meeting_id) DO UPDATE SET status='pending',error=''",
        [id],
    )?;
    Ok(cutoff)
}
pub fn finish_recap(
    c: &Connection,
    id: &str,
    result: std::result::Result<(&str, &str), &str>,
) -> Result<bool> {
    let (body, read_at) = match result {
        Ok(saved) => saved,
        Err(error) => {
            return Ok(c.execute(
                "UPDATE meeting_recaps SET status='failed',error=?2 WHERE meeting_id=?1",
                params![id, error],
            )? != 0);
        }
    };
    let tx = c.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE meeting_recaps SET content=?2,read_at=?3,status='ready',error='',updated_at=datetime('now') WHERE meeting_id=?1",
        params![id, body, read_at],
    )?;
    if changed != 0 {
        tx.execute("DELETE FROM notes_fts WHERE meeting_id=?1", [id])?;
        tx.execute(
            "INSERT INTO notes_fts(meeting_id,body) VALUES(?1,?2)",
            params![id, body],
        )?;
    }
    tx.commit()?;
    Ok(changed != 0)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeetingRecord {
    pub id: String,
    pub title: String,
    pub context: String,
    pub language: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub duration_seconds: i64,
    pub line_count: i64,
    #[serde(default)]
    pub capture_interrupted: bool,
}
pub fn chosen_language(language: &str) -> Option<&str> {
    let language = language.trim();
    (!language.is_empty() && !language.eq_ignore_ascii_case("en")).then_some(language)
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineRecord {
    pub id: String,
    pub who: String,
    pub speaker: Option<i64>,
    pub text: String,
    pub start_time: f64,
    pub end_time: f64,
    /// What was first heard, when the line has been corrected.
    pub heard: Option<String>,
    /// Corrected at least once (a revert stays marked).
    pub edited: bool,
}
pub fn start(
    c: &Connection,
    title: &str,
    context: &str,
    language: &str,
    series_id: Option<&str>,
    mode: MeetingMode,
) -> Result<String> {
    let id = uuid::Uuid::new_v4().to_string();
    c.execute(
        "INSERT INTO meetings(id,title,context,language,series_id,mode) VALUES(?1,?2,?3,?4,?5,?6)",
        params![
            id,
            title,
            context,
            chosen_language(language).unwrap_or(""),
            series_id,
            mode.as_str()
        ],
    )?;
    Ok(id)
}
pub fn mode(c: &Connection, id: &str) -> MeetingMode {
    c.query_row("SELECT mode FROM meetings WHERE id=?1", [id], |r| {
        r.get::<_, String>(0)
    })
    .ok()
    .and_then(|s| MeetingMode::parse(&s))
    .unwrap_or_default()
}
pub fn set_recurrence(c: &Connection, meeting: &str, recurrence: &str) -> Result<()> {
    c.execute(
        "UPDATE meetings SET recurrence=?2 WHERE id=?1",
        params![meeting, recurrence],
    )?;
    Ok(())
}

pub fn recurrence(c: &Connection, meeting: &str) -> Result<Option<String>> {
    Ok(c.query_row(
        "SELECT recurrence FROM meetings WHERE id=?1",
        [meeting],
        |r| r.get(0),
    )
    .optional()?
    .flatten())
}

const SERIES_ELIGIBILITY: &str = "m.mode='team_meeting'
    AND NOT EXISTS (SELECT 1 FROM candidates WHERE meeting_id=m.id)";

pub fn eligible_for_series(c: &Connection, meeting: &str) -> Result<bool> {
    Ok(c.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM meetings m WHERE m.id=?1 AND {SERIES_ELIGIBILITY})"),
        [meeting],
        |r| r.get(0),
    )?)
}

pub fn series_candidates(
    c: &Connection,
    since: &str,
) -> Result<Vec<(String, String, Option<String>)>> {
    let mut statement = c.prepare(&format!(
        "SELECT m.id,m.started_at,m.recurrence FROM meetings m
         WHERE m.series_id IS NULL AND m.started_at>=?1 AND {SERIES_ELIGIBILITY}"
    ))?;
    Ok(statement
        .query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// A session shorter than either bound, with no call or calendar event, is offered for discard.
pub const DISCARD_LINES: i64 = 10;
pub const DISCARD_SECONDS: i64 = 120;

/// Store whether a call app or calendar event was present (a new meeting).
pub fn set_signal(c: &Connection, id: &str, on: bool) -> Result<()> {
    c.execute(
        "UPDATE meetings SET signal=?2 WHERE id=?1",
        params![id, on as i64],
    )?;
    Ok(())
}

pub fn signal(c: &Connection, id: &str) -> Result<Option<i64>> {
    Ok(
        c.query_row("SELECT signal FROM meetings WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .optional()?
        .flatten(),
    )
}

/// The 0 a finish deferred while a calendar lookup was pending, once it found nothing.
pub fn settle_signal_zero(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "UPDATE meetings SET signal=0 WHERE id=?1 AND signal IS NULL AND ended_at IS NOT NULL",
        [id],
    )?;
    Ok(())
}

/// Mark a signal; it never goes back to 0.
pub fn raise_signal(c: &Connection, id: &str) -> Result<()> {
    c.execute("UPDATE meetings SET signal=1 WHERE id=?1", [id])?;
    Ok(())
}

/// The discard rule. NULL (an old meeting) counts as a signal, so `signal IS 0`.
pub fn discardable(c: &Connection, id: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM meetings m WHERE m.id=?1
           AND m.signal IS 0 AND m.ended_at IS NOT NULL
           AND ((SELECT count(*) FROM meeting_lines l WHERE l.meeting_id=m.id)<?2
                OR m.duration_seconds<?3)
           AND m.mode NOT IN ('interviewer','interview')
           AND NOT EXISTS (SELECT 1 FROM candidates WHERE meeting_id=m.id))",
        params![id, DISCARD_LINES, DISCARD_SECONDS],
        |r| r.get(0),
    )?)
}

pub fn set_attendees(c: &Connection, meeting: &str, names: &[String]) -> Result<()> {
    let json = if names.is_empty() {
        None
    } else {
        Some(
            serde_json::to_string(names)
                .map_err(|_| DbError::Storage("cannot encode attendees"))?,
        )
    };
    c.execute(
        "UPDATE meetings SET attendees=?2 WHERE id=?1",
        params![meeting, json],
    )?;
    Ok(())
}
pub fn attendees(c: &Connection, meeting: &str) -> Result<Vec<String>> {
    let json: Option<String> = c.query_row(
        "SELECT attendees FROM meetings WHERE id=?1",
        [meeting],
        |r| r.get(0),
    )?;
    Ok(json
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}
pub fn add_line(
    c: &Connection,
    meeting_id: &str,
    who: &str,
    speaker: Option<i64>,
    text: &str,
    start_time: f64,
    end_time: f64,
) -> Result<String> {
    let id = uuid::Uuid::new_v4().to_string();
    c.execute("INSERT INTO meeting_lines(id,meeting_id,who,speaker,text,start_time,end_time) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![id,meeting_id,who,speaker,text,start_time,end_time])?;
    Ok(id)
}
/// One matching line with its meeting.
pub struct LineHit {
    pub meeting: String,
    pub title: String,
    pub started_at: String,
    pub id: String,
    pub who: String,
    pub speaker: Option<i64>,
    pub text: String,
    pub start_time: f64,
}
pub fn search_lines(
    c: &Connection,
    query: &str,
    meeting: Option<&str>,
    limit: usize,
) -> Result<Vec<LineHit>> {
    let mut s = c.prepare(
        "SELECT l.meeting_id,m.title,m.started_at,l.id,l.who,l.speaker,l.text,l.start_time
         FROM meeting_lines l JOIN meetings m ON m.id=l.meeting_id
         WHERE instr(lower(l.text),lower(?1))>0 AND (?2 IS NULL OR l.meeting_id=?2)
         ORDER BY m.started_at DESC,l.start_time LIMIT ?3",
    )?;
    Ok(
        s.query_map(params![query, meeting, limit.min(500) as i64], |r| {
            Ok(LineHit {
                meeting: r.get(0)?,
                title: r.get(1)?,
                started_at: r.get(2)?,
                id: r.get(3)?,
                who: r.get(4)?,
                speaker: r.get(5)?,
                text: r.get(6)?,
                start_time: r.get(7)?,
            })
        })?
        .collect::<std::result::Result<_, _>>()?,
    )
}
pub fn finish(c: &Connection, meeting_id: &str, duration_seconds: i64) -> Result<()> {
    c.execute(
        "UPDATE meetings SET ended_at=datetime('now'),duration_seconds=?2,capture_interrupted=0 WHERE id=?1",
        params![meeting_id, duration_seconds],
    )?;
    Ok(())
}
/// End the meeting and store its settled signal in the same statement: a failure leaves it
/// unfinished, with the NULL it had while recording.
pub fn finish_with_signal(
    c: &Connection,
    meeting_id: &str,
    duration_seconds: i64,
    signal: Option<i64>,
) -> Result<()> {
    c.execute(
        "UPDATE meetings SET ended_at=datetime('now'),duration_seconds=?2,capture_interrupted=0,
           signal=?3 WHERE id=?1",
        params![meeting_id, duration_seconds, signal],
    )?;
    Ok(())
}
pub fn reopen(c: &Connection, id: &str) -> Result<()> {
    c.query_row(
        // Unknown again while recording, unless it is already 1: only a settled finish writes 0.
        "UPDATE meetings SET ended_at=NULL,capture_interrupted=0,
           signal=CASE WHEN signal=1 THEN 1 END WHERE id=?1 RETURNING id",
        [id],
        |_| Ok(()),
    )
    .optional()?
    .ok_or(DbError::Sqlite(rusqlite::Error::QueryReturnedNoRows))
}

/// Reconcile abandoned captures during startup, with exclusive daemon ownership held.
pub fn interrupt_open_captures(c: &Connection) -> Result<usize> {
    Ok(c.execute(
        "UPDATE meetings
         SET capture_interrupted=1,
             duration_seconds=COALESCE(
                 (SELECT CAST(MAX(end_time) AS INTEGER) FROM meeting_lines WHERE meeting_id=meetings.id),
                 duration_seconds)
         WHERE ended_at IS NULL AND capture_interrupted=0",
        [],
    )?)
}

pub fn set_language(c: &Connection, id: &str, language: &str) -> Result<()> {
    c.execute(
        "UPDATE meetings SET language=?2 WHERE id=?1",
        params![id, chosen_language(language).unwrap_or("")],
    )?;
    Ok(())
}
pub fn rename(c: &Connection, meeting_id: &str, title: &str) -> Result<()> {
    c.execute(
        "UPDATE meetings SET title=?2 WHERE id=?1",
        params![meeting_id, title],
    )?;
    Ok(())
}
pub fn untitled(c: &Connection, limit: usize) -> Result<Vec<(String, String)>> {
    let mut statement = c.prepare(
        "WITH newest AS (SELECT id,started_at,rowid AS ordinal FROM meetings WHERE instr(title,'Session · ')=1 ORDER BY started_at DESC,rowid DESC LIMIT ?1)
         SELECT id FROM newest WHERE (SELECT count(*) FROM meeting_lines WHERE meeting_id=newest.id)>=2 ORDER BY started_at DESC,ordinal DESC",
    )?;
    statement
        .query_map([limit as i64], |row| row.get::<_, String>(0))?
        .map(|found| {
            let id = found?;
            let names = speaker_names(c, &id)?;
            Ok((id.clone(), transcript_excerpt(c, &id, 6000, &names)?))
        })
        .collect()
}
pub fn delete(c: &Connection, meeting_id: &str) -> Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute("DELETE FROM meetings WHERE id=?1", [meeting_id])?;
    tx.execute("DELETE FROM notes_fts WHERE meeting_id=?1", [meeting_id])?;
    tx.commit()?;
    Ok(())
}
pub fn list(c: &Connection, limit: usize) -> Result<Vec<MeetingRecord>> {
    search(c, "", limit)
}
pub fn get(c: &Connection, id: &str) -> Result<Option<MeetingRecord>> {
    Ok(c.query_row(
        "SELECT m.id,m.title,m.context,m.language,m.started_at,m.ended_at,m.duration_seconds,
           (SELECT count(*) FROM meeting_lines l WHERE l.meeting_id=m.id),m.capture_interrupted
         FROM meetings m WHERE m.id=?1",
        [id],
        |r| {
            Ok(MeetingRecord {
                id: r.get(0)?,
                title: r.get(1)?,
                context: r.get(2)?,
                language: chosen_language(&r.get::<_, String>(3)?).map(str::to_owned),
                started_at: r.get(4)?,
                ended_at: r.get(5)?,
                duration_seconds: r.get(6)?,
                line_count: r.get(7)?,
                capture_interrupted: r.get(8)?,
            })
        },
    )
    .optional()?)
}
pub fn search(c: &Connection, query: &str, limit: usize) -> Result<Vec<MeetingRecord>> {
    let mut s=c.prepare(
        "SELECT m.id,m.title,m.context,m.language,m.started_at,m.ended_at,m.duration_seconds,
           (SELECT count(*) FROM meeting_lines l WHERE l.meeting_id=m.id),m.capture_interrupted
         FROM meetings m
         WHERE ?1='' OR instr(lower(m.title),lower(?1))>0 OR instr(lower(m.context),lower(?1))>0
           OR EXISTS(SELECT 1 FROM meeting_lines l WHERE l.meeting_id=m.id AND instr(lower(l.text),lower(?1))>0)
           OR m.id IN (SELECT meeting_id FROM notes_fts WHERE notes_fts MATCH ?3)
         ORDER BY m.started_at DESC,m.rowid DESC LIMIT ?2")?;
    let q = query.trim();
    let fts = format!("\"{}\"", q.replace('"', "\"\""));
    Ok(s.query_map(params![q, limit.min(500) as i64, fts], |r| {
        Ok(MeetingRecord {
            id: r.get(0)?,
            title: r.get(1)?,
            context: r.get(2)?,
            language: chosen_language(&r.get::<_, String>(3)?).map(str::to_owned),
            started_at: r.get(4)?,
            ended_at: r.get(5)?,
            duration_seconds: r.get(6)?,
            line_count: r.get(7)?,
            capture_interrupted: r.get(8)?,
        })
    })?
    .collect::<std::result::Result<_, _>>()?)
}
const LINE_COLS: &str = "id,who,speaker,text,start_time,end_time,heard,edited_at IS NOT NULL";
fn line_row(r: &rusqlite::Row, o: usize) -> rusqlite::Result<LineRecord> {
    Ok(LineRecord {
        id: r.get(o)?,
        who: r.get(o + 1)?,
        speaker: r.get(o + 2)?,
        text: r.get(o + 3)?,
        start_time: r.get(o + 4)?,
        end_time: r.get(o + 5)?,
        heard: r.get(o + 6)?,
        edited: r.get(o + 7)?,
    })
}
pub fn lines(c: &Connection, meeting_id: &str) -> Result<Vec<LineRecord>> {
    let mut s = c.prepare(&format!(
        "SELECT {LINE_COLS} FROM meeting_lines WHERE meeting_id=?1 ORDER BY start_time,rowid"
    ))?;
    Ok(s.query_map([meeting_id], |r| line_row(r, 0))?
        .collect::<std::result::Result<_, _>>()?)
}
pub fn line(c: &Connection, id: &str) -> Result<Option<LineRecord>> {
    Ok(c.query_row(
        &format!("SELECT {LINE_COLS} FROM meeting_lines WHERE id=?1"),
        [id],
        |r| line_row(r, 0),
    )
    .optional()?)
}
pub fn recent_lines(c: &Connection, meeting_id: &str, limit: usize) -> Result<Vec<LineRecord>> {
    let mut s=c.prepare("SELECT id,who,speaker,substr(text,1,8000),start_time,end_time,heard,edited_at IS NOT NULL FROM (SELECT rowid,id,who,speaker,text,start_time,end_time,heard,edited_at FROM meeting_lines WHERE meeting_id=?1 ORDER BY start_time DESC,rowid DESC LIMIT ?2) ORDER BY start_time,rowid")?;
    Ok(
        s.query_map(params![meeting_id, limit as i64], |r| line_row(r, 0))?
            .collect::<std::result::Result<_, _>>()?,
    )
}

pub fn recent_corrections(c: &Connection, limit: usize) -> Result<Vec<(String, String)>> {
    let mut statement = c.prepare(
        "SELECT l.heard,l.text FROM meeting_lines l JOIN meetings m ON m.id=l.meeting_id
         WHERE l.heard IS NOT NULL AND m.mode NOT IN ('interview','interviewer')
           AND NOT EXISTS (SELECT 1 FROM candidates WHERE meeting_id=m.id)
         ORDER BY l.edited_at DESC,l.rowid DESC LIMIT ?1",
    )?;
    Ok(statement
        .query_map([limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?)
}

pub struct EditedLine {
    pub meeting_id: String,
    pub text: String,
    pub heard: Option<String>,
}
/// Replace a line's text. `heard` keeps the first text heard; editing back to it clears `heard`
/// but `edited_at` stays. `None` means no such line.
pub fn edit_line(c: &Connection, id: &str, text: &str) -> Result<Option<EditedLine>> {
    Ok(c.query_row(
        "UPDATE meeting_lines SET
           heard=CASE WHEN COALESCE(heard,text)=?2 THEN NULL ELSE COALESCE(heard,text) END,
           text=?2,edited_at=strftime('%Y-%m-%d %H:%M:%f','now')
         WHERE id=?1 RETURNING meeting_id,text,heard",
        params![id, text],
        |r| {
            Ok(EditedLine {
                meeting_id: r.get(0)?,
                text: r.get(1)?,
                heard: r.get(2)?,
            })
        },
    )
    .optional()?)
}
/// Bookmark or unbookmark a line; false when the line does not exist.
pub fn set_bookmark(c: &Connection, line: &str, on: bool) -> Result<bool> {
    let found = if on {
        c.execute(
            "INSERT OR IGNORE INTO line_bookmarks(line_id,meeting_id)
             SELECT id,meeting_id FROM meeting_lines WHERE id=?1",
            [line],
        )?;
        c.query_row(
            "SELECT 1 FROM meeting_lines WHERE id=?1",
            [line],
            |_| Ok(()),
        )
        .optional()?
        .is_some()
    } else {
        c.execute("DELETE FROM line_bookmarks WHERE line_id=?1", [line])?;
        c.query_row(
            "SELECT 1 FROM meeting_lines WHERE id=?1",
            [line],
            |_| Ok(()),
        )
        .optional()?
        .is_some()
    };
    Ok(found)
}
pub fn bookmarks(c: &Connection, meeting_id: &str) -> Result<Vec<LineRecord>> {
    let mut s = c.prepare(
        "SELECT l.id,l.who,l.speaker,l.text,l.start_time,l.end_time,l.heard,l.edited_at IS NOT NULL
         FROM line_bookmarks b JOIN meeting_lines l ON l.id=b.line_id
         WHERE b.meeting_id=?1 ORDER BY l.start_time,l.rowid",
    )?;
    Ok(s.query_map([meeting_id], |r| line_row(r, 0))?
        .collect::<std::result::Result<_, _>>()?)
}
pub fn bookmarked_ids(c: &Connection, meeting_id: &str) -> Result<HashSet<String>> {
    let mut s = c.prepare("SELECT line_id FROM line_bookmarks WHERE meeting_id=?1")?;
    Ok(s.query_map([meeting_id], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NoteChunk {
    pub id: i64,
    pub t0: f64,
    pub t1: f64,
    pub last_line: i64,
    pub body: String,
    pub created_at: String,
    /// When the lines were read to write this chunk (milliseconds); None for old rows.
    pub read_at: Option<String>,
}
pub fn add_chunk(c: &Connection, meeting_id: &str, chunk: &NoteChunk) -> Result<()> {
    c.execute(
        "INSERT INTO meeting_note_chunks(meeting_id,t0,t1,last_line,body,read_at) VALUES(?1,?2,?3,?4,?5,?6)",
        params![meeting_id, chunk.t0, chunk.t1, chunk.last_line, chunk.body, chunk.read_at],
    )?;
    Ok(())
}
/// Whether a line was corrected at or after the read time of the chunk that covers it.
pub fn edited_after_chunk(c: &Connection, meeting_id: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM (
             SELECT last_line, COALESCE(read_at, created_at) AS r,
                    LAG(last_line, 1, 0) OVER (ORDER BY id) AS prev
             FROM meeting_note_chunks WHERE meeting_id=?1) ch
           JOIN meeting_lines l ON l.meeting_id=?1 AND l.rowid>ch.prev AND l.rowid<=ch.last_line
           WHERE l.edited_at>=ch.r)",
        [meeting_id],
        |r| r.get(0),
    )?)
}
pub fn update_chunk_body(c: &Connection, chunk_id: i64, body: &str, read_at: &str) -> Result<()> {
    c.execute(
        "UPDATE meeting_note_chunks SET body=?2,read_at=?3 WHERE id=?1",
        params![chunk_id, body, read_at],
    )?;
    Ok(())
}
pub fn chunks(c: &Connection, meeting_id: &str) -> Result<Vec<NoteChunk>> {
    let mut s = c.prepare(
        "SELECT t0,t1,last_line,body,created_at,id,read_at FROM meeting_note_chunks WHERE meeting_id=?1 ORDER BY id",
    )?;
    Ok(s.query_map([meeting_id], |r| {
        Ok(NoteChunk {
            t0: r.get(0)?,
            t1: r.get(1)?,
            last_line: r.get(2)?,
            body: r.get(3)?,
            created_at: r.get(4)?,
            id: r.get(5)?,
            read_at: r.get(6)?,
        })
    })?
    .collect::<std::result::Result<_, _>>()?)
}
pub fn lines_after(
    c: &Connection,
    meeting_id: &str,
    last_line: i64,
) -> Result<Vec<(i64, LineRecord)>> {
    let mut s = c.prepare(&format!(
        "SELECT rowid,{LINE_COLS} FROM meeting_lines WHERE meeting_id=?1 AND rowid>?2 ORDER BY rowid"
    ))?;
    Ok(s.query_map(params![meeting_id, last_line], |r| {
        Ok((r.get(0)?, line_row(r, 1)?))
    })?
    .collect::<std::result::Result<_, _>>()?)
}
pub fn label(names: &BTreeMap<String, String>, who: &str, speaker: Option<i64>) -> String {
    match who {
        "me" => "You".into(),
        "room" => "Someone in the room".into(),
        _ => match speaker {
            Some(n) => names
                .get(&n.to_string())
                .cloned()
                .unwrap_or_else(|| format!("Speaker {}", n + 1)),
            None => names.get("them").cloned().unwrap_or_else(|| "Them".into()),
        },
    }
}
pub fn format_lines(lines: &[LineRecord], names: &BTreeMap<String, String>) -> String {
    lines
        .iter()
        .map(|l| format!("{}: {}\n", label(names, &l.who, l.speaker), l.text))
        .collect()
}

pub fn transcript_excerpt(
    c: &Connection,
    meeting_id: &str,
    max_chars: usize,
    names: &BTreeMap<String, String>,
) -> Result<String> {
    let mut statement = c.prepare(
        "SELECT who,speaker,text FROM meeting_lines WHERE meeting_id=?1 ORDER BY start_time,rowid",
    )?;
    let lines = statement
        .query_map([meeting_id], |r| {
            let (who, speaker, text): (String, Option<i64>, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?);
            Ok(format!("{}: {text}\n", label(names, &who, speaker)))
        })?
        .collect::<std::result::Result<Vec<String>, _>>()?;
    let total: usize = lines.iter().map(|l| l.chars().count()).sum();
    if total <= max_chars {
        return Ok(lines.concat());
    }
    let half = max_chars / 2;
    let head: String = lines.iter().flat_map(|l| l.chars()).take(half).collect();
    let tail: String = lines
        .iter()
        .flat_map(|l| l.chars())
        .skip(total - half)
        .collect();
    Ok(format!(
        "{head}\n[Middle omitted; excerpts from the start and end]\n{tail}"
    ))
}
pub fn name_speaker(c: &Connection, meeting_id: &str, key: &str, name: &str) -> Result<()> {
    // An empty name stays as a row, so `changed_at` still sees the reset.
    let name = name.trim();
    c.execute(
        "INSERT INTO meeting_speakers(meeting_id,speaker_key,name,updated_at)
         VALUES(?1,?2,?3,strftime('%Y-%m-%d %H:%M:%f','now'))
         ON CONFLICT(meeting_id,speaker_key) DO UPDATE SET
           name=excluded.name,
           updated_at=excluded.updated_at",
        params![meeting_id, key, name],
    )?;
    Ok(())
}
/// The later of the last speaker rename and the last line edit.
pub fn changed_at(c: &Connection, meeting_id: &str) -> Result<Option<String>> {
    Ok(c.query_row(
        "SELECT MAX(t) FROM (
           SELECT updated_at AS t FROM meeting_speakers WHERE meeting_id=?1
           UNION ALL SELECT edited_at FROM meeting_lines WHERE meeting_id=?1)",
        [meeting_id],
        |r| r.get(0),
    )?)
}
pub fn speaker_names(c: &Connection, meeting_id: &str) -> Result<BTreeMap<String, String>> {
    let mut s = c.prepare(
        "SELECT speaker_key,name FROM meeting_speakers WHERE meeting_id=?1 AND name<>''",
    )?;
    Ok(s.query_map([meeting_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?)
}
pub fn format_duration(seconds: i64) -> String {
    let s = seconds.max(0);
    format!("{:02}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_candidates_filter_mode_candidate_series_and_start() {
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        let team = MeetingMode::TeamMeeting;
        let meeting = start(c, "Comet", "", "", None, team).unwrap();
        let date = get(c, &meeting).unwrap().unwrap().started_at;
        assert_eq!(recurrence(c, &meeting).unwrap(), None);
        set_recurrence(c, &meeting, "rec-comet").unwrap();
        assert_eq!(
            recurrence(c, &meeting).unwrap().as_deref(),
            Some("rec-comet")
        );
        for mode in [
            MeetingMode::Interview,
            MeetingMode::Interviewer,
            MeetingMode::General,
        ] {
            let id = start(c, "Echo", "", "", None, mode).unwrap();
            assert!(!eligible_for_series(c, &id).unwrap());
        }
        let linked = start(c, "Nova", "", "", None, team).unwrap();
        c.execute(
            "INSERT INTO candidates(id,meeting_id) VALUES ('ember',?1),('lunar',NULL)",
            [&linked],
        )
        .unwrap();
        assert!(!eligible_for_series(c, &linked).unwrap());
        assert!(eligible_for_series(c, &meeting).unwrap());
        let series = crate::db::items::series_create(c, "Mica").unwrap();
        start(c, "Quartz", "", "", Some(&series), team).unwrap();
        let old = start(c, "Beryl", "", "", None, team).unwrap();
        c.execute(
            "UPDATE meetings SET started_at='2000-01-01' WHERE id=?1",
            [&old],
        )
        .unwrap();
        assert_eq!(
            series_candidates(c, &date).unwrap(),
            [(meeting, date, Some("rec-comet".into()))]
        );
    }

    #[test]
    fn attendees_round_trip_and_tolerate_missing_or_corrupt_names() {
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        let id = start(c, "", "", "", None, MeetingMode::General).unwrap();
        let names = ["Kiran Rao".to_owned(), "Ann Lee".to_owned()];
        set_attendees(c, &id, &names).unwrap();
        assert_eq!(attendees(c, &id).unwrap(), names);

        set_attendees(c, &id, &[]).unwrap();
        let stored: Option<String> = c
            .query_row("SELECT attendees FROM meetings WHERE id=?1", [&id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(stored, None);
        assert!(attendees(c, &id).unwrap().is_empty());

        c.execute("UPDATE meetings SET attendees='[' WHERE id=?1", [&id])
            .unwrap();
        assert!(attendees(c, &id).unwrap().is_empty());
    }

    #[test]
    fn recent_corrections_limit_the_newest_eligible_edits() {
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        c.execute_batch(
            "INSERT INTO meetings(id,mode) VALUES ('a','general'),('b','general'),
               ('i','interview'),('j','interviewer'),('k','general');
             INSERT INTO candidates(id,meeting_id) VALUES ('linked','k'),('unlinked',NULL);
             INSERT INTO meeting_lines(id,meeting_id,who,heard,text,edited_at) VALUES
               ('1','a','me','one','first','02'),
               ('2','b','me','two','second','03'),
               ('3','a','me','old','oldest','01'),
               ('4','i','me','x','private','04'),
               ('5','j','me','x','private','05'),
               ('6','k','me','x','private','06'),
               ('7','a','me',NULL,'restored','07');",
        )
        .unwrap();
        assert_eq!(
            recent_corrections(c, 2).unwrap(),
            [
                ("two".into(), "second".into()),
                ("one".into(), "first".into())
            ]
        );
    }

    #[test]
    fn old_english_rows_and_cleared_choices_read_as_no_choice() {
        let db = crate::db::Database::in_memory().unwrap();
        let c = db.connection();
        let id = start(c, "Old", "", "en", None, MeetingMode::General).unwrap();
        assert_eq!(get(c, &id).unwrap().unwrap().language, None);
        c.execute("UPDATE meetings SET language='en' WHERE id=?1", [&id])
            .unwrap();
        assert_eq!(get(c, &id).unwrap().unwrap().language, None);
        assert_eq!(search(c, "", 10).unwrap()[0].language, None);
        set_language(c, &id, "pl").unwrap();
        assert_eq!(
            get(c, &id).unwrap().unwrap().language.as_deref(),
            Some("pl")
        );
        set_language(c, &id, "en").unwrap();
        assert_eq!(
            c.query_row("SELECT language FROM meetings WHERE id=?1", [&id], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
            ""
        );
    }
    use crate::db::Database;

    #[test]
    fn capture_reconciliation_preserves_saved_history_and_is_idempotent() {
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        let captured = start(c, "Captured", "", "en", None, MeetingMode::General).unwrap();
        let empty = start(c, "Empty", "", "en", None, MeetingMode::General).unwrap();
        let closed = start(c, "Closed", "", "en", None, MeetingMode::General).unwrap();
        add_line(c, &captured, "them", None, "long line", 1.0, 7.9).unwrap();
        add_line(c, &captured, "me", None, "overlap", 4.0, 5.0).unwrap();
        finish(c, &closed, 15).unwrap();
        let closed_before = get(c, &closed).unwrap();
        c.execute(
            "INSERT INTO meeting_recaps(meeting_id,content,status) VALUES(?1,'indexed recap','ready')",
            [&captured],
        )
        .unwrap();
        c.execute(
            "INSERT INTO notes_fts(meeting_id,body) VALUES(?1,'indexed recap')",
            [&captured],
        )
        .unwrap();
        let recap_before = recap(c, &captured).unwrap();

        assert_eq!(interrupt_open_captures(c).unwrap(), 2);
        assert_eq!(interrupt_open_captures(c).unwrap(), 0);
        let recovered = search(c, "indexed recap", 10).unwrap().pop().unwrap();
        assert_eq!(recovered.id, captured);
        assert!(recovered.capture_interrupted);
        assert_eq!(recovered.ended_at, None);
        assert_eq!(recovered.duration_seconds, 7);
        assert_eq!(recovered.line_count, 2);
        assert_eq!(recap(c, &captured).unwrap(), recap_before);
        let empty = get(c, &empty).unwrap().unwrap();
        assert!(empty.capture_interrupted);
        assert_eq!(empty.ended_at, None);
        assert_eq!(empty.duration_seconds, 0);
        assert_eq!(get(c, &closed).unwrap(), closed_before);

        reopen(c, &captured).unwrap();
        assert!(!get(c, &captured).unwrap().unwrap().capture_interrupted);
        assert_eq!(interrupt_open_captures(c).unwrap(), 1);
        finish(c, &captured, 12).unwrap();
        assert!(!get(c, &captured).unwrap().unwrap().capture_interrupted);
        assert_eq!(interrupt_open_captures(c).unwrap(), 0);
    }

    #[test]
    fn archive_search_and_lifecycle() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let id = start(
            c,
            "Orchid review",
            "Saffron agenda",
            "en",
            None,
            Default::default(),
        )
        .unwrap();
        add_line(c, &id, "me", None, "Piñata %_ shipment", 4.0, 5.0).unwrap();
        add_line(c, &id, "them", Some(1), "Earlier", 1.0, 2.0).unwrap();
        let other = start(c, "Other", "", "en", None, Default::default()).unwrap();
        for q in ["ORCHID", "saffron", "%_", "Piñata"] {
            let found = search(c, q, 10).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].id, id);
        }
        assert!(search(c, "%_missing", 10).unwrap().is_empty());
        assert_eq!(lines(c, &id).unwrap()[0].text, "Earlier");
        assert_eq!(
            list(c, 10)
                .unwrap()
                .iter()
                .find(|m| m.id == id)
                .unwrap()
                .line_count,
            2
        );
        assert!(
            list(c, 10)
                .unwrap()
                .iter()
                .find(|m| m.id == id)
                .unwrap()
                .ended_at
                .is_none()
        );
        finish(c, &id, 75).unwrap();
        let record = list(c, 10)
            .unwrap()
            .into_iter()
            .find(|m| m.id == id)
            .unwrap();
        assert_eq!(record.duration_seconds, 75);
        assert!(record.ended_at.is_some());
        reopen(c, &id).unwrap();
        assert!(
            list(c, 10)
                .unwrap()
                .iter()
                .find(|m| m.id == id)
                .unwrap()
                .ended_at
                .is_none()
        );
        rename(c, &id, "Renamed").unwrap();
        assert_eq!(search(c, "Renamed", 10).unwrap()[0].id, id);
        name_speaker(c, &id, "two", "Ada").unwrap();
        name_speaker(c, &id, "two", "Bea").unwrap();
        assert_eq!(speaker_names(c, &id).unwrap()["two"], "Bea");
        let cutoff = begin_recap(c, &id).unwrap();
        finish_recap(c, &id, Ok(("zebra approval", &cutoff))).unwrap();
        assert_eq!(search(c, "zebra", 10).unwrap()[0].id, id);
        for q in ["'", "+", ")", "NEAR / *"] {
            search(c, q, 10).unwrap();
        }
        let cutoff = begin_recap(c, &id).unwrap();
        finish_recap(c, &id, Ok(("ready text", &cutoff))).unwrap();
        begin_recap(c, &id).unwrap();
        assert_eq!(recap(c, &id).unwrap().unwrap().content, "ready text");
        finish_recap(c, &id, Err("provider failed")).unwrap();
        assert_eq!(recap(c, &id).unwrap().unwrap().status, "failed");
        delete(c, &id).unwrap();
        assert!(lines(c, &id).unwrap().is_empty());
        assert!(search(c, "ready text", 10).unwrap().is_empty());
        assert_eq!(list(c, 10).unwrap()[0].id, other);
        assert!(!finish_recap(c, &id, Ok(("late", &cutoff))).unwrap());
        assert!(recap(c, &id).unwrap().is_none());
    }

    #[test]
    fn bounded_transcript_and_chunks() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let id = start(c, "Session · 09:00", "", "en", None, Default::default()).unwrap();
        for n in 0..1000 {
            let text = format!("line-{n} {}", "界".repeat(500));
            add_line(c, &id, "them", Some(0), &text, n as f64, n as f64 + 1.0).unwrap();
        }
        let excerpt = transcript_excerpt(c, &id, 6000, &BTreeMap::new()).unwrap();
        assert!(excerpt.contains("line-0") && excerpt.contains("line-999"));
        assert!(excerpt.contains("Middle omitted"));
        assert!(!excerpt.contains("line-500"));
        assert!(
            excerpt.chars().count()
                <= 6000
                    + "\n[Middle omitted; excerpts from the start and end]\n"
                        .chars()
                        .count()
        );
        assert_eq!(recent_lines(c, &id, 3).unwrap().len(), 3);
        assert!(
            recent_lines(c, &id, 3).unwrap()[0]
                .text
                .starts_with("line-997")
        );
        assert_eq!(lines(c, &id).unwrap().len(), 1000);
        assert_eq!(untitled(c, 1).unwrap().len(), 1);
        add_chunk(
            c,
            &id,
            &NoteChunk {
                t0: 0.0,
                t1: 1.0,
                last_line: 1,
                body: "summary".into(),
                created_at: String::new(),
                ..Default::default()
            },
        )
        .unwrap();
        let saved_chunks = chunks(c, &id).unwrap();
        assert_eq!(saved_chunks.len(), 1);
        assert!(!saved_chunks[0].created_at.is_empty());
        assert_eq!(lines_after(c, &id, 1).unwrap().len(), 999);
        delete(c, &id).unwrap();
        assert!(chunks(c, &id).unwrap().is_empty());
    }

    #[test]
    fn duration_format() {
        assert_eq!(format_duration(0), "00:00");
        assert_eq!(format_duration(63), "01:03");
        assert_eq!(format_duration(3700), "61:40");
        assert_eq!(format_duration(-42), "00:00");
    }

    #[test]
    fn notes_search_finds_only_the_indexed_meeting_and_delete_removes_it() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let older = start(c, "Old", "", "en", None, Default::default()).unwrap();
        let newer = start(c, "New", "", "en", None, Default::default()).unwrap();
        for (id, body) in [(&older, "maple decision"), (&newer, "cedar decision")] {
            let cutoff = begin_recap(c, id).unwrap();
            finish_recap(c, id, Ok((body, &cutoff))).unwrap();
        }
        let found = search(c, "cedar", 10).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, newer);
        for query in ["'", "+", ")", "NEAR / *"] {
            search(c, query, 10).unwrap();
        }
        delete(c, &newer).unwrap();
        assert!(search(c, "cedar", 10).unwrap().is_empty());
        assert_eq!(search(c, "maple", 10).unwrap()[0].id, older);
    }

    #[test]
    fn recent_lines_keep_the_last_three_in_time_order() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let id = start(c, "Call", "", "en", None, Default::default()).unwrap();
        for n in [4, 1, 3, 2] {
            add_line(
                c,
                &id,
                "them",
                None,
                &format!("utterance {n}"),
                n as f64,
                n as f64,
            )
            .unwrap();
        }
        let recent = recent_lines(c, &id, 3).unwrap();
        assert_eq!(
            recent
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["utterance 2", "utterance 3", "utterance 4"]
        );
        assert_eq!(lines(c, &id).unwrap().len(), 4);
    }

    #[test]
    fn renamed_meeting_and_replaced_speaker_are_visible() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let id = start(c, "Before", "", "en", None, Default::default()).unwrap();
        rename(c, &id, "After").unwrap();
        let listed = list(c, 10).unwrap();
        assert_eq!(listed[0].title, "After");
        name_speaker(c, &id, "speaker-a", "Mira").unwrap();
        let first_ts = changed_at(c, &id).unwrap().unwrap();
        name_speaker(c, &id, "speaker-a", "Nora").unwrap();
        let second_ts = changed_at(c, &id).unwrap().unwrap();
        assert!(second_ts >= first_ts);
        let names = speaker_names(c, &id).unwrap();
        assert_eq!(names.len(), 1);
        assert_eq!(names["speaker-a"], "Nora");
        name_speaker(c, &id, "speaker-a", "  ").unwrap();
        assert!(speaker_names(c, &id).unwrap().is_empty());
        // Clearing a name is a rename too: notes written before it are stale.
        assert!(changed_at(c, &id).unwrap().unwrap() >= second_ts);
    }

    #[test]
    fn edit_line_keeps_the_first_heard_text_and_reverts() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let m = start(c, "T", "", "en", None, Default::default()).unwrap();
        let l = add_line(c, &m, "them", None, "Anna", 0.0, 1.0).unwrap();
        let first = edit_line(c, &l, "Hannah").unwrap().unwrap();
        assert_eq!(
            (
                first.meeting_id.as_str(),
                first.text.as_str(),
                first.heard.as_deref()
            ),
            (m.as_str(), "Hannah", Some("Anna"))
        );
        let second = edit_line(c, &l, "Hanna").unwrap().unwrap();
        assert_eq!(second.heard.as_deref(), Some("Anna"));
        let back = edit_line(c, &l, "Anna").unwrap().unwrap();
        assert_eq!(back.heard, None);
        let rec = &lines(c, &m).unwrap()[0];
        assert_eq!(
            (rec.text.as_str(), rec.heard.as_deref(), rec.edited),
            ("Anna", None, true)
        );
        assert!(edit_line(c, "nope", "x").unwrap().is_none());
    }

    #[test]
    fn changed_at_is_the_later_of_renames_and_edits() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let m = start(c, "T", "", "en", None, Default::default()).unwrap();
        let l = add_line(c, &m, "them", None, "a", 0.0, 1.0).unwrap();
        assert_eq!(changed_at(c, &m).unwrap(), None);
        edit_line(c, &l, "b").unwrap();
        let edited = changed_at(c, &m).unwrap().unwrap();
        c.execute(
            "UPDATE meeting_lines SET edited_at='2000-01-01 00:00:00.000' WHERE id=?1",
            [&l],
        )
        .unwrap();
        name_speaker(c, &m, "0", "Ada").unwrap();
        let renamed = changed_at(c, &m).unwrap().unwrap();
        assert!(renamed >= edited && renamed.as_str() > "2000-01-01 00:00:00.000");
        edit_line(c, &l, "c").unwrap();
        assert!(changed_at(c, &m).unwrap().unwrap() >= renamed);
    }

    #[test]
    fn bookmarks_follow_the_line_and_cascade() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let m = start(c, "T", "", "en", None, Default::default()).unwrap();
        let late = add_line(c, &m, "them", None, "late", 5.0, 6.0).unwrap();
        let early = add_line(c, &m, "me", None, "early", 1.0, 2.0).unwrap();
        assert!(!set_bookmark(c, "nope", true).unwrap());
        assert!(set_bookmark(c, &late, true).unwrap());
        assert!(set_bookmark(c, &late, true).unwrap());
        assert!(set_bookmark(c, &early, true).unwrap());
        let ids = bookmarked_ids(c, &m).unwrap();
        assert_eq!(ids.len(), 2);
        let texts: Vec<_> = bookmarks(c, &m)
            .unwrap()
            .into_iter()
            .map(|l| l.text)
            .collect();
        assert_eq!(texts, ["early", "late"]);
        assert!(set_bookmark(c, &early, false).unwrap());
        assert_eq!(bookmarked_ids(c, &m).unwrap().len(), 1);
        delete(c, &m).unwrap();
        let left: i64 = c
            .query_row("SELECT COUNT(*) FROM line_bookmarks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn an_edit_after_its_chunk_was_read_is_detected() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let m = start(c, "T", "", "en", None, Default::default()).unwrap();
        let first = add_line(c, &m, "them", None, "one", 0.0, 1.0).unwrap();
        let row = |id: &str| -> i64 {
            c.query_row("SELECT rowid FROM meeting_lines WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .unwrap()
        };
        let second = add_line(c, &m, "them", None, "two", 1.0, 2.0).unwrap();
        for (line, read_at) in [
            (&first, "2026-11-04 10:00:00.000"),
            (&second, "2026-11-04 10:00:00.000"),
        ] {
            add_chunk(
                c,
                &m,
                &NoteChunk {
                    last_line: row(line),
                    body: "b".into(),
                    read_at: Some(read_at.into()),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        assert!(!edited_after_chunk(c, &m).unwrap());
        // A correction older than the chunk's read time is already in it.
        c.execute(
            "UPDATE meeting_lines SET edited_at='2026-11-04 09:59:59.999' WHERE id=?1",
            [&second],
        )
        .unwrap();
        assert!(!edited_after_chunk(c, &m).unwrap());
        // One at or after the read time is not, whichever chunk covers it.
        c.execute(
            "UPDATE meeting_lines SET edited_at='2026-11-04 10:00:00.000' WHERE id=?1",
            [&second],
        )
        .unwrap();
        assert!(edited_after_chunk(c, &m).unwrap());
    }

    #[test]
    fn chunk_and_recap_remember_when_they_were_read() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let m = start(c, "T", "", "en", None, Default::default()).unwrap();
        add_chunk(
            c,
            &m,
            &NoteChunk {
                body: "old".into(),
                read_at: Some("2020-01-01 00:00:00.000".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let chunk = chunks(c, &m).unwrap().remove(0);
        assert_eq!(chunk.read_at.as_deref(), Some("2020-01-01 00:00:00.000"));
        update_chunk_body(c, chunk.id, "new", "2021-01-01 00:00:00.000").unwrap();
        let chunk = chunks(c, &m).unwrap().remove(0);
        assert_eq!(
            (chunk.body.as_str(), chunk.read_at.as_deref()),
            ("new", Some("2021-01-01 00:00:00.000"))
        );
        let first = begin_recap(c, &m).unwrap();
        assert_eq!(first.len(), 23);
        assert!(recap(c, &m).unwrap().unwrap().read_at.is_none());
        finish_recap(c, &m, Ok(("saved", "2000-01-01 00:00:00.000"))).unwrap();
        begin_recap(c, &m).unwrap();
        assert_eq!(
            recap(c, &m).unwrap().unwrap().read_at.as_deref(),
            Some("2000-01-01 00:00:00.000")
        );
    }

    #[test]
    fn untitled_limit_applies_before_skipping_short_transcripts() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let ready = start(c, "Session · 10:00", "", "en", None, Default::default()).unwrap();
        add_line(c, &ready, "me", None, "first", 0.0, 1.0).unwrap();
        add_line(c, &ready, "them", None, "second", 1.0, 2.0).unwrap();
        let short = start(c, "Session · 10:01", "", "en", None, Default::default()).unwrap();
        add_line(c, &short, "me", None, "only", 0.0, 1.0).unwrap();
        assert!(untitled(c, 1).unwrap().is_empty());
        let eligible = untitled(c, 2).unwrap();
        assert_eq!(eligible.len(), 1);
        assert_eq!(eligible[0].0, ready);
        assert_eq!(eligible[0].1, "You: first\nThem: second\n");
    }

    #[test]
    fn recap_retries_keep_previous_content_until_a_new_result() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let id = start(c, "Review", "", "en", None, Default::default()).unwrap();
        assert!(recap(c, &id).unwrap().is_none());
        let first = begin_recap(c, &id).unwrap();
        assert_eq!(recap(c, &id).unwrap().unwrap().status, "pending");
        finish_recap(c, &id, Ok(("first pass", &first))).unwrap();
        let saved = recap(c, &id).unwrap().unwrap();
        begin_recap(c, &id).unwrap();
        let r = recap(c, &id).unwrap().unwrap();
        assert_eq!(
            (r.content.as_str(), r.status.as_str(), r.error.as_str()),
            ("first pass", "pending", "")
        );
        finish_recap(c, &id, Err("timeout")).unwrap();
        let r = recap(c, &id).unwrap().unwrap();
        assert_eq!(
            (r.content.as_str(), r.status.as_str(), r.error.as_str()),
            ("first pass", "failed", "timeout")
        );
        assert_eq!(r.read_at, saved.read_at);
        assert_eq!(r.updated_at, saved.updated_at);
        assert_eq!(search(c, "first pass", 10).unwrap()[0].id, id);
        assert!(!finish_recap(c, "absent", Ok(("late", &first))).unwrap());
        assert!(recap(c, "absent").unwrap().is_none());
        finish_recap(c, &id, Err("")).unwrap();
        assert_eq!(recap(c, &id).unwrap().unwrap().status, "failed");
    }

    #[test]
    fn failed_recap_index_write_rolls_back_body_and_cutoff() {
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let id = start(c, "Review", "", "en", None, Default::default()).unwrap();
        c.execute_batch(
            "DROP TABLE notes_fts;
            CREATE TABLE notes_fts(meeting_id TEXT, body TEXT CHECK(body != 'replacement'));",
        )
        .unwrap();
        let first = begin_recap(c, &id).unwrap();
        finish_recap(c, &id, Ok(("original", &first))).unwrap();
        begin_recap(c, &id).unwrap();
        let before = recap(c, &id).unwrap();
        assert!(finish_recap(c, &id, Ok(("replacement", "later"))).is_err());
        assert_eq!(recap(c, &id).unwrap(), before);
        let body: String = c
            .query_row("SELECT body FROM notes_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(body, "original");
    }

    #[test]
    fn format_lines_uses_app_speaker_labels() {
        let utterances = [
            LineRecord {
                id: "1".into(),
                who: "me".into(),
                speaker: Some(9),
                text: "hello".into(),
                start_time: 0.0,
                end_time: 1.0,
                heard: None,
                edited: false,
            },
            LineRecord {
                id: "2".into(),
                who: "other".into(),
                speaker: None,
                text: "welcome".into(),
                start_time: 1.0,
                end_time: 2.0,
                heard: None,
                edited: false,
            },
            LineRecord {
                id: "3".into(),
                who: "other".into(),
                speaker: Some(2),
                text: "next".into(),
                start_time: 2.0,
                end_time: 3.0,
                heard: None,
                edited: false,
            },
            LineRecord {
                id: "4".into(),
                who: "room".into(),
                speaker: Some(0),
                text: "passing by".into(),
                start_time: 3.0,
                end_time: 4.0,
                heard: None,
                edited: false,
            },
        ];
        assert_eq!(
            format_lines(&utterances, &BTreeMap::new()),
            "You: hello\nThem: welcome\nSpeaker 3: next\nSomeone in the room: passing by\n"
        );
        let mut names = BTreeMap::new();
        names.insert("2".into(), "Ada".into());
        names.insert("them".into(), "Panel".into());
        assert_eq!(label(&names, "me", Some(2)), "You");
        assert_eq!(label(&names, "room", Some(2)), "Someone in the room");
        assert_eq!(label(&names, "them", Some(2)), "Ada");
        assert_eq!(label(&names, "them", Some(0)), "Speaker 1");
        assert_eq!(label(&names, "them", None), "Panel");
        assert_eq!(label(&BTreeMap::new(), "them", None), "Them");
        assert_eq!(
            format_lines(&utterances, &names),
            "You: hello\nPanel: welcome\nAda: next\nSomeone in the room: passing by\n"
        );
        let database = Database::in_memory().unwrap();
        let c = database.connection();
        let id = start(c, "Named", "", "en", None, Default::default()).unwrap();
        add_line(c, &id, "them", Some(2), "from ada", 0.0, 1.0).unwrap();
        add_line(c, &id, "them", None, "from panel", 1.0, 2.0).unwrap();
        add_line(c, &id, "them", Some(0), "from one", 2.0, 3.0).unwrap();
        assert_eq!(
            transcript_excerpt(c, &id, 6000, &names).unwrap(),
            "Ada: from ada\nPanel: from panel\nSpeaker 1: from one\n"
        );
    }

    #[test]
    fn discardable_rule() {
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        let short = |mode| {
            let id = start(c, "Orbit", "", "", None, mode).unwrap();
            finish(c, &id, 30).unwrap();
            id
        };
        let id = short(MeetingMode::General);
        // NULL (recorded before the signal column) is never discardable.
        assert!(!discardable(c, &id).unwrap());
        set_signal(c, &id, false).unwrap();
        assert!(discardable(c, &id).unwrap());
        raise_signal(c, &id).unwrap();
        assert!(!discardable(c, &id).unwrap());

        // Long and many lines: kept. Either short bound alone makes it discardable.
        let long = short(MeetingMode::TeamMeeting);
        set_signal(c, &long, false).unwrap();
        finish(c, &long, DISCARD_SECONDS).unwrap();
        for i in 0..DISCARD_LINES {
            add_line(
                c,
                &long,
                "them",
                None,
                "Hello there",
                i as f64,
                i as f64 + 1.0,
            )
            .unwrap();
        }
        assert!(!discardable(c, &long).unwrap());
        finish(c, &long, DISCARD_SECONDS - 1).unwrap();
        assert!(discardable(c, &long).unwrap());

        // Unfinished meetings are not discardable.
        let open = start(c, "Open", "", "", None, MeetingMode::General).unwrap();
        set_signal(c, &open, false).unwrap();
        assert!(!discardable(c, &open).unwrap());

        for mode in [MeetingMode::Interviewer, MeetingMode::Interview] {
            let id = short(mode);
            set_signal(c, &id, false).unwrap();
            assert!(!discardable(c, &id).unwrap());
        }
        let linked = short(MeetingMode::General);
        set_signal(c, &linked, false).unwrap();
        c.execute(
            "INSERT INTO candidates(id,meeting_id) VALUES ('ember',?1)",
            [&linked],
        )
        .unwrap();
        assert!(!discardable(c, &linked).unwrap());
    }
}
