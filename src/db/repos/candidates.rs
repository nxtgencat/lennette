//! Interviewer mode: a candidate, their documents and the question bank for one interview.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Result;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candidate {
    pub id: String,
    pub name: String,
    pub local_only: bool,
    pub meeting_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Document {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub text: String,
    #[serde(skip_serializing)]
    pub original: Option<Vec<u8>>,
    pub mime: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Question {
    pub id: String,
    pub candidate_id: String,
    pub text: String,
    pub source: String,
    pub competency: Option<String>,
    pub status: String,
    pub note: Option<String>,
    pub position: i64,
}

/// Fields to change; `None` leaves a field alone.
#[derive(Debug, Default, Deserialize)]
pub struct QuestionPatch {
    pub text: Option<String>,
    pub status: Option<String>,
    pub note: Option<String>,
    pub competency: Option<String>,
}

const COLUMNS: &str = "id, name, local_only, meeting_id, created_at";

fn candidate_row(row: &rusqlite::Row) -> rusqlite::Result<Candidate> {
    Ok(Candidate {
        id: row.get(0)?,
        name: row.get(1)?,
        local_only: row.get::<_, i64>(2)? != 0,
        meeting_id: row.get(3)?,
        created_at: row.get(4)?,
    })
}

pub fn create(connection: &Connection, name: &str) -> Result<Candidate> {
    let id = Uuid::new_v4().to_string();
    connection.execute(
        "INSERT INTO candidates (id, name) VALUES (?1, ?2)",
        params![id, name.trim()],
    )?;
    Ok(get(connection, &id)?.expect("just inserted"))
}

pub fn get(connection: &Connection, id: &str) -> Result<Option<Candidate>> {
    Ok(connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM candidates WHERE id = ?1"),
            params![id],
            candidate_row,
        )
        .optional()?)
}

/// Candidates without a meeting first, then the most recent.
pub fn list(connection: &Connection) -> Result<Vec<Candidate>> {
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM candidates ORDER BY meeting_id IS NOT NULL, rowid DESC"
    ))?;
    let rows = statement.query_map([], candidate_row)?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

pub fn link_meeting(connection: &Connection, id: &str, meeting_id: &str) -> Result<()> {
    connection.execute(
        "UPDATE candidates SET meeting_id = ?2 WHERE id = ?1",
        params![id, meeting_id],
    )?;
    Ok(())
}

pub fn set_local_only(connection: &Connection, id: &str, on: bool) -> Result<bool> {
    Ok(connection.execute(
        "UPDATE candidates SET local_only = ?2 WHERE id = ?1",
        params![id, on],
    )? > 0)
}

/// What the candidate said (far side, or `room`: beside the mic) in a meeting: the only text a quote may come from.
pub fn said(connection: &Connection, meeting: &str) -> Vec<String> {
    let Ok(mut statement) = connection.prepare(
        "SELECT text FROM meeting_lines WHERE meeting_id = ?1 AND who IN ('them', 'room')",
    ) else {
        return Vec::new();
    };
    statement
        .query_map(params![meeting], |r| r.get(0))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

/// Tie a chat started before the meeting exists to the candidate, so deletion finds it.
pub fn link_conversation(connection: &Connection, id: &str, conversation: &str) -> Result<()> {
    connection.execute(
        "INSERT OR IGNORE INTO candidate_conversations VALUES (?1, ?2)",
        params![id, conversation],
    )?;
    Ok(())
}

/// The candidate linked to a meeting, if any.
pub fn for_meeting(connection: &Connection, meeting_id: &str) -> Result<Option<Candidate>> {
    Ok(connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM candidates WHERE meeting_id = ?1"),
            params![meeting_id],
            candidate_row,
        )
        .optional()?)
}

pub fn for_conversation(connection: &Connection, conversation: &str) -> Result<Option<String>> {
    Ok(connection
        .query_row(
            "SELECT c.id FROM candidates c
             WHERE c.meeting_id IN
                     (SELECT meeting_id FROM meeting_conversations WHERE conversation_id = ?1)
                OR c.id IN
                     (SELECT candidate_id FROM candidate_conversations WHERE conversation_id = ?1)
             ORDER BY c.local_only DESC
             LIMIT 1",
            [conversation],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn add_document(
    connection: &Connection,
    candidate_id: &str,
    kind: &str,
    name: &str,
    text: &str,
    original: Option<&[u8]>,
    mime: &str,
) -> Result<Document> {
    let id = Uuid::new_v4().to_string();
    connection.execute(
        "INSERT INTO candidate_documents (id, candidate_id, kind, name, text, original, mime)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, candidate_id, kind, name, text, original, mime],
    )?;
    Ok(Document {
        id,
        kind: kind.to_owned(),
        name: name.to_owned(),
        text: text.to_owned(),
        original: original.map(Vec::from),
        mime: mime.to_owned(),
    })
}

pub fn documents(connection: &Connection, candidate_id: &str) -> Result<Vec<Document>> {
    let mut statement = connection.prepare(
        "SELECT id, kind, name, text, original, mime FROM candidate_documents
         WHERE candidate_id = ?1 ORDER BY rowid",
    )?;
    let rows = statement.query_map(params![candidate_id], |row| {
        Ok(Document {
            id: row.get(0)?,
            kind: row.get(1)?,
            name: row.get(2)?,
            text: row.get(3)?,
            original: row.get(4)?,
            mime: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

const QUESTION_COLUMNS: &str = "id, candidate_id, text, source, competency, status, note, position";

fn question_row(row: &rusqlite::Row) -> rusqlite::Result<Question> {
    Ok(Question {
        id: row.get(0)?,
        candidate_id: row.get(1)?,
        text: row.get(2)?,
        source: row.get(3)?,
        competency: row.get(4)?,
        status: row.get(5)?,
        note: row.get(6)?,
        position: row.get(7)?,
    })
}

/// Append a planned question at the end of the bank.
pub fn add_question(
    connection: &Connection,
    candidate_id: &str,
    text: &str,
    source: &str,
    competency: Option<&str>,
) -> Result<Question> {
    let id = Uuid::new_v4().to_string();
    connection.execute(
        "INSERT INTO interview_questions (id, candidate_id, text, source, competency, position)
         VALUES (?1, ?2, ?3, ?4, ?5,
           (SELECT COALESCE(MAX(position), -1) + 1 FROM interview_questions WHERE candidate_id = ?2))",
        params![id, candidate_id, text, source, competency],
    )?;
    Ok(question(connection, &id)?.expect("just inserted"))
}

pub fn question(connection: &Connection, id: &str) -> Result<Option<Question>> {
    Ok(connection
        .query_row(
            &format!("SELECT {QUESTION_COLUMNS} FROM interview_questions WHERE id = ?1"),
            params![id],
            question_row,
        )
        .optional()?)
}

pub fn questions(connection: &Connection, candidate_id: &str) -> Result<Vec<Question>> {
    let mut statement = connection.prepare(&format!(
        "SELECT {QUESTION_COLUMNS} FROM interview_questions WHERE candidate_id = ?1 ORDER BY position, rowid"
    ))?;
    let rows = statement.query_map(params![candidate_id], question_row)?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// Apply a patch; false when the question does not exist. A bad status fails the CHECK.
pub fn update_question(connection: &Connection, id: &str, patch: &QuestionPatch) -> Result<bool> {
    let changed = connection.execute(
        "UPDATE interview_questions SET text = COALESCE(?2, text), status = COALESCE(?3, status),
           note = COALESCE(?4, note), competency = COALESCE(?5, competency) WHERE id = ?1",
        params![id, patch.text, patch.status, patch.note, patch.competency],
    )?;
    Ok(changed > 0)
}

/// Number the listed questions 0.. in the given order; others of the candidate keep their relative order after them.
pub fn reorder(connection: &Connection, candidate_id: &str, ids: &[String]) -> Result<()> {
    let tx = connection.unchecked_transaction()?;
    let mut position = 0;
    for id in ids {
        position += tx.execute(
            "UPDATE interview_questions SET position = ?3 WHERE id = ?1 AND candidate_id = ?2",
            params![id, candidate_id, position],
        )? as i64;
    }
    // shortcut: unlisted questions all go to the end with the same position, ties break by rowid.
    tx.execute(
        "UPDATE interview_questions SET position = ?2 WHERE candidate_id = ?1 AND id NOT IN (SELECT value FROM json_each(?3))",
        params![candidate_id, position, serde_json::to_string(ids).unwrap_or_default()],
    )?;
    Ok(tx.commit()?)
}

/// Drop generated questions nobody has used yet (still planned, no note), so a regenerate replaces them.
pub fn clear_unused_generated(connection: &Connection, candidate_id: &str) -> Result<usize> {
    Ok(connection.execute(
        "DELETE FROM interview_questions WHERE candidate_id = ?1 AND status = 'planned'
           AND COALESCE(note, '') = '' AND source <> 'manual'",
        params![candidate_id],
    )?)
}

pub fn delete_question(connection: &Connection, id: &str) -> Result<bool> {
    Ok(connection.execute("DELETE FROM interview_questions WHERE id = ?1", params![id])? > 0)
}

/// Ids of local-only interviews' meetings and of the chats about them, so agents never list them.
pub fn local_only_ids(connection: &Connection) -> Result<std::collections::HashSet<String>> {
    let mut statement = connection.prepare(
        "SELECT meeting_id FROM candidates WHERE local_only = 1 AND meeting_id IS NOT NULL
         UNION SELECT mc.conversation_id FROM meeting_conversations mc
           JOIN candidates c ON c.meeting_id = mc.meeting_id WHERE c.local_only = 1
         UNION SELECT cc.conversation_id FROM candidate_conversations cc
           JOIN candidates c ON c.id = cc.candidate_id WHERE c.local_only = 1",
    )?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// Remove the candidate, their documents and questions, and the linked meeting with every
/// row that hangs off it, in one transaction. Returns false when the candidate is unknown.
pub fn delete_all(connection: &Connection, id: &str) -> Result<bool> {
    let tx = connection.unchecked_transaction()?;
    let Some(candidate) = get(&tx, id)? else {
        return Ok(false);
    };
    tx.execute(
        "DELETE FROM conversations WHERE id IN (SELECT conversation_id FROM candidate_conversations WHERE candidate_id = ?1)",
        params![id],
    )?;
    if let Some(meeting) = candidate.meeting_id {
        // Chat about the interview is candidate data too; messages cascade from the conversation.
        tx.execute(
            "DELETE FROM conversations WHERE id IN (SELECT conversation_id FROM meeting_conversations WHERE meeting_id = ?1)",
            params![meeting],
        )?;
        tx.execute("DELETE FROM meetings WHERE id = ?1", params![meeting])?;
        tx.execute(
            "DELETE FROM notes_fts WHERE meeting_id = ?1",
            params![meeting],
        )?;
        tx.execute(
            "DELETE FROM meeting_speakers WHERE meeting_id = ?1",
            params![meeting],
        )?;
    }
    tx.execute("DELETE FROM candidates WHERE id = ?1", params![id])?;
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Database, conversations, meetings};

    fn count(c: &Connection, table: &str) -> i64 {
        c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn crud_order_and_listing() {
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        let a = create(c, " Ada ").unwrap();
        assert!(a.name == "Ada" && !a.local_only && a.meeting_id.is_none());
        let b = create(c, "Bo").unwrap();
        let m = meetings::start(c, "", "", "en", None, Default::default()).unwrap();
        link_meeting(c, &a.id, &m).unwrap();
        // Unlinked first, then recent.
        let names: Vec<_> = list(c).unwrap().into_iter().map(|x| x.name).collect();
        assert_eq!(names, ["Bo", "Ada"]);
        assert_eq!(for_meeting(c, &m).unwrap().unwrap().id, a.id);
        assert!(
            set_local_only(c, &b.id, true).unwrap() && get(c, &b.id).unwrap().unwrap().local_only
        );
        assert!(!set_local_only(c, "nope", true).unwrap());

        add_document(c, &a.id, "cv", "cv.md", "Built Rust", None, "").unwrap();
        assert!(add_document(c, &a.id, "other", "x", "y", None, "").is_err());
        assert_eq!(documents(c, &a.id).unwrap()[0].text, "Built Rust");

        let q1 = add_question(c, &a.id, "Q1?", "Built Rust", Some("rust")).unwrap();
        let q2 = add_question(c, &a.id, "Q2?", "Built Rust", None).unwrap();
        let q3 = add_question(c, &a.id, "Q3?", "Built Rust", None).unwrap();
        assert_eq!((q1.position, q2.position, q3.position), (0, 1, 2));
        reorder(c, &a.id, &[q3.id.clone(), q1.id.clone()]).unwrap();
        let ids: Vec<_> = questions(c, &a.id)
            .unwrap()
            .into_iter()
            .map(|q| q.id)
            .collect();
        assert_eq!(ids, [q3.id.clone(), q1.id.clone(), q2.id.clone()]);

        let patch = QuestionPatch {
            status: Some("asked".into()),
            note: Some("said X".into()),
            ..QuestionPatch::default()
        };
        assert!(update_question(c, &q1.id, &patch).unwrap());
        let got = question(c, &q1.id).unwrap().unwrap();
        assert!(
            got.status == "asked" && got.note.as_deref() == Some("said X") && got.text == "Q1?"
        );
        let bad = QuestionPatch {
            status: Some("later".into()),
            ..QuestionPatch::default()
        };
        assert!(update_question(c, &q1.id, &bad).is_err());
        assert!(!update_question(c, "nope", &QuestionPatch::default()).unwrap());
        assert!(delete_question(c, &q2.id).unwrap() && !delete_question(c, &q2.id).unwrap());
    }

    #[test]
    fn conversation_candidate_lookup_prefers_local_only() {
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        let local = create(c, "Ada").unwrap();
        set_local_only(c, &local.id, true).unwrap();
        let ordinary = create(c, "Ordinary").unwrap();
        let meeting = meetings::start(c, "Ordinary", "", "en", None, Default::default()).unwrap();
        link_meeting(c, &ordinary.id, &meeting).unwrap();
        let prep = conversations::create(c, "Prep", 1).unwrap();
        link_conversation(c, &local.id, &prep).unwrap();
        let meeting_chat = conversations::create(c, "Meeting", 2).unwrap();
        c.execute(
            "INSERT INTO meeting_conversations VALUES (?1, ?2)",
            [&meeting, &meeting_chat],
        )
        .unwrap();
        let cross = conversations::create(c, "Cross", 3).unwrap();
        c.execute(
            "INSERT INTO meeting_conversations VALUES (?1, ?2)",
            [&meeting, &cross],
        )
        .unwrap();
        link_conversation(c, &local.id, &cross).unwrap();
        let unlinked = conversations::create(c, "Unlinked", 4).unwrap();

        assert_eq!(for_conversation(c, &prep).unwrap(), Some(local.id.clone()));
        assert_eq!(
            for_conversation(c, &meeting_chat).unwrap(),
            Some(ordinary.id)
        );
        assert_eq!(for_conversation(c, &cross).unwrap(), Some(local.id));
        assert_eq!(for_conversation(c, &unlinked).unwrap(), None);
    }

    #[test]
    fn document_original_round_trips() {
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        let candidate = create(c, "Ada").unwrap();
        let bytes = [0, 255, 1, 128];
        let added = add_document(
            c,
            &candidate.id,
            "cv",
            "cv.pdf",
            "Extracted text",
            Some(&bytes),
            "application/pdf",
        )
        .unwrap();
        let fetched = documents(c, &candidate.id).unwrap();
        assert_eq!(fetched, [added]);
        assert_eq!(fetched[0].original.as_deref(), Some(bytes.as_slice()));
        assert_eq!(fetched[0].mime, "application/pdf");
        assert!(
            !serde_json::to_string(&fetched[0])
                .unwrap()
                .contains("original")
        );
    }

    #[test]
    fn regenerate_keeps_used_and_manual_questions() {
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        let a = create(c, "Ada").unwrap();
        let unused = add_question(c, &a.id, "Unused?", "Built Rust", None).unwrap();
        let asked = add_question(c, &a.id, "Asked?", "Built Rust", None).unwrap();
        let noted = add_question(c, &a.id, "Noted?", "Built Rust", None).unwrap();
        let manual = add_question(c, &a.id, "Mine?", "manual", None).unwrap();
        let patch = |status: Option<&str>, note: Option<&str>| QuestionPatch {
            status: status.map(Into::into),
            note: note.map(Into::into),
            ..Default::default()
        };
        update_question(c, &asked.id, &patch(Some("asked"), None)).unwrap();
        update_question(c, &noted.id, &patch(None, Some("said X"))).unwrap();
        assert_eq!(clear_unused_generated(c, &a.id).unwrap(), 1);
        let left: Vec<_> = questions(c, &a.id)
            .unwrap()
            .into_iter()
            .map(|q| q.id)
            .collect();
        assert!(!left.contains(&unused.id));
        assert_eq!(left, [asked.id, noted.id, manual.id]);
    }

    #[test]
    fn delete_all_leaves_nothing_of_the_interview() {
        let db = Database::in_memory().unwrap();
        let c = db.connection();
        let keep = create(c, "Keep").unwrap();
        add_question(c, &keep.id, "K?", "k", None).unwrap();
        let other = meetings::start(c, "Other", "", "en", None, Default::default()).unwrap();
        meetings::add_line(c, &other, "me", None, "other talk", 0.0, 1.0).unwrap();

        let a = create(c, "Ada").unwrap();
        let m = meetings::start(c, "Ada", "", "en", None, Default::default()).unwrap();
        link_meeting(c, &a.id, &m).unwrap();
        add_document(c, &a.id, "cv", "cv.md", "Built Rust", None, "").unwrap();
        add_question(c, &a.id, "Q?", "Built Rust", None).unwrap();
        let built = meetings::add_line(c, &m, "them", None, "I built it", 0.0, 1.0).unwrap();
        meetings::set_bookmark(c, &built, true).unwrap();
        meetings::add_chunk(
            c,
            &m,
            &meetings::NoteChunk {
                t0: 0.0,
                t1: 1.0,
                body: "notes".into(),
                last_line: 1,
                created_at: String::new(),
                ..Default::default()
            },
        )
        .unwrap();
        let cutoff = meetings::begin_recap(c, &m).unwrap();
        meetings::finish_recap(c, &m, Ok(("recap text", &cutoff))).unwrap();
        c.execute(
            "INSERT INTO meeting_items (id, meeting_id, kind, text) VALUES ('i', ?1, 'action', 'x')",
            params![m],
        )
        .unwrap();
        meetings::name_speaker(c, &m, "1", "Ada").unwrap();
        set_local_only(c, &a.id, true).unwrap();
        c.execute("INSERT INTO conversations (id, title, created_at, updated_at) VALUES ('conv', 't', 0, 0)", []).unwrap();
        c.execute(
            "INSERT INTO meeting_conversations VALUES (?1, 'conv')",
            params![m],
        )
        .unwrap();

        c.execute("INSERT INTO conversations (id, title, created_at, updated_at) VALUES ('prep', 't', 0, 0)", []).unwrap();
        link_conversation(c, &a.id, "prep").unwrap();
        let hidden = local_only_ids(c).unwrap();
        assert!(hidden.contains(&m) && hidden.contains("conv") && !hidden.contains(&other));
        assert!(hidden.contains("prep"));
        assert!(delete_all(c, &a.id).unwrap());
        assert!(!delete_all(c, &a.id).unwrap());
        for table in [
            "meeting_lines",
            "meeting_note_chunks",
            "meeting_recaps",
            "meeting_items",
            "meeting_conversations",
            "conversations",
            "notes_fts",
            "meeting_speakers",
            "line_bookmarks",
            "candidate_documents",
        ] {
            let left: i64 = match table {
                "meeting_lines"
                | "meeting_note_chunks"
                | "meeting_recaps"
                | "meeting_items"
                | "meeting_speakers"
                | "line_bookmarks"
                | "notes_fts" => c
                    .query_row(
                        &format!("SELECT COUNT(*) FROM {table} WHERE meeting_id = ?1"),
                        params![m],
                        |r| r.get(0),
                    )
                    .unwrap(),
                _ => count(c, table),
            };
            assert_eq!(left, 0, "{table}");
        }
        assert_eq!(count(c, "candidate_conversations"), 0);
        assert_eq!(count(c, "meetings"), 1);
        assert_eq!(count(c, "candidates"), 1);
        assert_eq!(count(c, "interview_questions"), 1);
        assert_eq!(count(c, "meeting_lines"), 1);
    }
}
