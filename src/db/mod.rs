//! Database handles, schema upgrades, and repository access.
mod encryption;
pub mod repos;
pub mod schema;

pub use repos::conversations;
pub use repos::exports;
pub use repos::items;
pub use repos::library;
pub use repos::meetings;
pub use repos::profiles;
pub use repos::recipes;
pub use repos::screenshots;
pub use repos::sessions;
pub use repos::settings;
pub use repos::voice;
pub use schema::seed;

use rusqlite::Connection;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("database I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Storage(&'static str),
}
pub type Result<T> = std::result::Result<T, DbError>;

pub struct Database {
    connection: Connection,
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::prepare(encryption::open(path.as_ref())?)
    }

    /// Unlock a database `open` already prepared: per-connection pragmas only, no schema work.
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self> {
        let connection = encryption::open(path.as_ref())?;
        connection.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON; PRAGMA temp_store=MEMORY;")?;
        Ok(Self { connection })
    }

    pub fn in_memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::in_memory()
    }

    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    pub fn connection_mut(&mut self) -> &mut Connection {
        &mut self.connection
    }

    fn prepare(connection: Connection) -> Result<Self> {
        connection.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON; PRAGMA temp_store=MEMORY;")?;
        connection.execute_batch(schema::SCHEMA)?;
        // One writer at a time: concurrent first opens (daemon, MCP, tests) otherwise both
        // see a column missing and both add it ("duplicate column name").
        connection.execute_batch("BEGIN IMMEDIATE")?;
        let upgraded = (|| -> Result<()> {
            // Databases made before coverage was tracked by line id lack this column.
            let has_last_line: bool = connection.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('meeting_note_chunks') WHERE name = 'last_line'",
                [],
                |r| r.get(0),
            )?;
            if !has_last_line {
                connection.execute_batch(
                    "ALTER TABLE meeting_note_chunks ADD COLUMN last_line INTEGER NOT NULL DEFAULT 0",
                )?;
            }
            let has_series: bool = connection.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('meetings') WHERE name = 'series_id'",
                [],
                |r| r.get(0),
            )?;
            if !has_series {
                connection.execute_batch("ALTER TABLE meetings ADD COLUMN series_id TEXT")?;
            }
            let has_mode: bool = connection.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('meetings') WHERE name = 'mode'",
                [],
                |r| r.get(0),
            )?;
            if !has_mode {
                connection.execute_batch(
                    "ALTER TABLE meetings ADD COLUMN mode TEXT NOT NULL DEFAULT 'general'",
                )?;
            }
            // Transcribe again (#174): items are never extracted again from lines up to here.
            let has_items_kept: bool = connection.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('meetings') WHERE name = 'items_kept_through'",
                [],
                |r| r.get(0),
            )?;
            if !has_items_kept {
                connection.execute_batch(
                    "ALTER TABLE meetings ADD COLUMN items_kept_through INTEGER NOT NULL DEFAULT 0",
                )?;
            }
            let has_original: bool = connection.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('candidate_documents')
                 WHERE name = 'original'",
                [],
                |r| r.get(0),
            )?;
            if !has_original {
                connection
                    .execute_batch("ALTER TABLE candidate_documents ADD COLUMN original BLOB")?;
            }
            let has_mime: bool = connection.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('candidate_documents')
                 WHERE name = 'mime'",
                [],
                |r| r.get(0),
            )?;
            if !has_mime {
                connection.execute_batch(
                    "ALTER TABLE candidate_documents ADD COLUMN mime TEXT NOT NULL DEFAULT ''",
                )?;
            }
            let has_notes_sha256: bool = connection.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('meeting_exports')
                 WHERE name = 'notes_sha256'",
                [],
                |r| r.get(0),
            )?;
            if !has_notes_sha256 {
                connection
                    .execute_batch("ALTER TABLE meeting_exports ADD COLUMN notes_sha256 TEXT")?;
            }
            let has_speaker_updated_at: bool = connection.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('meeting_speakers')
                 WHERE name = 'updated_at'",
                [],
                |r| r.get(0),
            )?;
            if !has_speaker_updated_at {
                connection
                    .execute_batch("ALTER TABLE meeting_speakers ADD COLUMN updated_at TEXT")?;
            }
            // Additive columns for databases made before these fields existed.
            for (table, column, decl) in [
                ("meetings", "attendees", "TEXT"),
                ("meetings", "attendee_emails", "TEXT"),
                (
                    "meetings",
                    "capture_interrupted",
                    "INTEGER NOT NULL DEFAULT 0",
                ),
                ("meeting_lines", "heard", "TEXT"),
                ("meeting_lines", "edited_at", "TEXT"),
                ("meeting_note_chunks", "read_at", "TEXT"),
                ("meeting_recaps", "read_at", "TEXT"),
                ("messages", "sources", "TEXT"),
                ("meeting_exports", "write_id", "TEXT"),
                ("meeting_exports", "ownership", "TEXT"),
                ("meeting_items", "minor", "INTEGER NOT NULL DEFAULT 0"),
                ("meeting_recaps", "generated", "TEXT"),
                ("meeting_recaps", "edited_at", "TEXT"),
                ("meeting_recaps", "replaced_edit", "TEXT"),
                ("meeting_items", "filed", "TEXT"),
                ("meetings", "recurrence", "TEXT"),
                ("meetings", "split_at", "TEXT"),
                ("meetings", "split_from", "TEXT"),
                ("series", "recurrence", "TEXT"),
                ("meetings", "signal", "INTEGER"),
                (
                    "context_profiles",
                    "project_folder",
                    "TEXT NOT NULL DEFAULT ''",
                ),
                (
                    "context_profiles",
                    "watch_rules",
                    "TEXT NOT NULL DEFAULT '[]'",
                ),
            ] {
                let present: bool = connection.query_row(
                    "SELECT COUNT(*) > 0 FROM pragma_table_info(?1) WHERE name = ?2",
                    [table, column],
                    |r| r.get(0),
                )?;
                if !present {
                    connection.execute_batch(&format!(
                        "ALTER TABLE {table} ADD COLUMN {column} {decl}"
                    ))?;
                }
            }
            connection.execute_batch(
                "CREATE UNIQUE INDEX IF NOT EXISTS idx_series_recurrence
                 ON series(recurrence) WHERE recurrence IS NOT NULL",
            )?;
            let version: i64 = connection.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            if version < 2 {
                // The old begin overwrote coverage, and the old failure cleared only the body.
                connection.execute_batch(
                    "UPDATE meeting_recaps SET read_at=NULL
                     WHERE status IN ('pending','failed') OR trim(coalesce(read_at,''))='';
                     UPDATE meeting_recaps SET error='Could not write the meeting notes.'
                     WHERE status='failed';
                     UPDATE meeting_recaps AS r
                     SET content=(SELECT min(body) FROM notes_fts WHERE meeting_id=r.meeting_id)
                     WHERE status='failed' AND trim(content)=''
                       AND (SELECT count(DISTINCT body) FROM notes_fts
                            WHERE meeting_id=r.meeting_id)=1
                       AND EXISTS (SELECT 1 FROM notes_fts
                                   WHERE meeting_id=r.meeting_id AND trim(body)!='');
                     DELETE FROM notes_fts;
                     INSERT INTO notes_fts (meeting_id, body)
                     SELECT meeting_id, content FROM meeting_recaps r
                     WHERE trim(content)!='';
                     PRAGMA user_version = 2;",
                )?;
            }
            Ok(())
        })();
        match upgraded {
            Ok(()) => connection.execute_batch("COMMIT")?,
            Err(error) => {
                let _ = connection.execute_batch("ROLLBACK");
                return Err(error);
            }
        }
        seed::seed_listen_modes(&connection)?;
        recipes::seed_once(&connection)?;
        profiles::migrate_legacy(&connection)?;
        Ok(Self { connection })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_interrupted_column_is_added_without_reconciling_history() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(schema::SCHEMA).unwrap();
        c.execute_batch(
            "INSERT INTO meetings (id, ended_at, duration_seconds)
             VALUES ('open', NULL, 0), ('closed', '2026-11-29 12:00:00', 30);",
        )
        .unwrap();
        let db = Database::prepare(c).unwrap();
        let c = db.connection();
        let open = meetings::get(c, "open").unwrap().unwrap();
        assert!(!open.capture_interrupted);
        let closed = meetings::get(c, "closed").unwrap().unwrap();
        assert!(!closed.capture_interrupted);
        assert_eq!(closed.ended_at.as_deref(), Some("2026-11-29 12:00:00"));
        assert_eq!(closed.duration_seconds, 30);
    }

    #[test]
    fn attendee_emails_column_is_added_to_an_old_database() {
        let dir = std::env::temp_dir().join(format!("nm-emails-old-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("h.db");
        let id = {
            let db = Database::open(&path).unwrap();
            let c = db.connection();
            let id = meetings::start(c, "Kept", "", "en", None, Default::default()).unwrap();
            c.execute_batch("ALTER TABLE meetings DROP COLUMN attendee_emails")
                .unwrap();
            id
        };
        let db = Database::open(&path).unwrap();
        let c = db.connection();
        assert!(meetings::attendee_emails(c, &id).unwrap().is_empty());
        meetings::set_attendee_emails(c, &id, &["a@example.test".into()]).unwrap();
        assert_eq!(
            meetings::attendee_emails(c, &id).unwrap(),
            ["a@example.test"]
        );
        assert_eq!(meetings::get(c, &id).unwrap().unwrap().title, "Kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recap_edit_columns_are_added_to_an_old_database_and_notes_keep_their_text() {
        let dir = std::env::temp_dir().join(format!("nm-recap-old-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("h.db");
        let id = {
            let db = Database::open(&path).unwrap();
            let c = db.connection();
            let id = meetings::start(c, "t", "", "en", None, Default::default()).unwrap();
            let cutoff = meetings::begin_recap(c, &id).unwrap();
            meetings::finish_recap(c, &id, Ok(("kept notes", &cutoff))).unwrap();
            c.execute_batch(
                "ALTER TABLE meeting_recaps DROP COLUMN generated;
                 ALTER TABLE meeting_recaps DROP COLUMN edited_at;
                 ALTER TABLE meeting_recaps DROP COLUMN replaced_edit;",
            )
            .unwrap();
            id
        };
        let db = Database::open(&path).unwrap();
        let r = meetings::recap(db.connection(), &id).unwrap().unwrap();
        assert_eq!(r.content, "kept notes");
        assert_eq!(
            (r.generated, r.edited_at, r.replaced_edit),
            (None, None, None)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn series_column_is_added_to_an_old_database() {
        let dir = std::env::temp_dir().join(format!("nm-old-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("h.db");
        drop(Database::open(&path).unwrap());
        {
            let db = Database::open(&path).unwrap();
            db.connection()
                .execute_batch("ALTER TABLE meetings DROP COLUMN series_id")
                .unwrap();
        }
        let db = Database::open(&path).unwrap();
        meetings::start(
            db.connection(),
            "t",
            "",
            "en",
            Some("s"),
            Default::default(),
        )
        .unwrap();
    }

    #[test]
    fn filed_column_is_added_to_an_old_database_and_items_keep_their_data() {
        let dir = std::env::temp_dir().join(format!("nm-filed-old-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("h.db");
        {
            let db = Database::open(&path).unwrap();
            let c = db.connection();
            let m = meetings::start(c, "t", "", "en", None, Default::default()).unwrap();
            crate::db::items::insert(
                c,
                &crate::db::items::NewItem {
                    meeting_id: &m,
                    kind: "action",
                    text: "Keep me",
                    owner: Some("Ann"),
                    ..Default::default()
                },
            )
            .unwrap();
            c.execute_batch("ALTER TABLE meeting_items DROP COLUMN filed")
                .unwrap();
        }
        let db = Database::open(&path).unwrap();
        let (text, owner, filed): (String, String, Option<String>) = db
            .connection()
            .query_row("SELECT text, owner, filed FROM meeting_items", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(
            (text.as_str(), owner.as_str(), filed),
            ("Keep me", "Ann", None)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn speaker_updated_at_column_is_added_to_an_old_database() {
        let dir = std::env::temp_dir().join(format!("nm-spk-old-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("h.db");
        {
            let db = Database::open(&path).unwrap();
            let c = db.connection();
            c.execute_batch(
                "DROP TABLE meeting_speakers;
                 CREATE TABLE meeting_speakers (
                   meeting_id TEXT NOT NULL,
                   speaker_key TEXT NOT NULL,
                   name TEXT NOT NULL,
                   PRIMARY KEY (meeting_id, speaker_key)
                 );
                 INSERT INTO meeting_speakers VALUES ('m1', '0', 'Old');",
            )
            .unwrap();
        }
        let db = Database::open(&path).unwrap();
        let c = db.connection();
        let has_col: bool = c
            .query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('meeting_speakers') WHERE name = 'updated_at'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(has_col);
        assert_eq!(meetings::speaker_names(c, "m1").unwrap()["0"], "Old");
        meetings::name_speaker(c, "m1", "0", "Ada").unwrap();
        let updated: Option<String> = c
            .query_row(
                "SELECT updated_at FROM meeting_speakers WHERE meeting_id = 'm1' AND speaker_key = '0'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(updated.is_some());
    }

    #[test]
    fn additive_columns_are_added_to_an_old_database() {
        let dir = std::env::temp_dir().join(format!("nm-lines-old-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("h.db");
        drop(Database::open(&path).unwrap());
        {
            let db = Database::open(&path).unwrap();
            db.connection()
                .execute_batch(
                    "DROP INDEX idx_series_recurrence;
                     ALTER TABLE meetings DROP COLUMN recurrence;
                     ALTER TABLE series DROP COLUMN recurrence;
                     ALTER TABLE meetings DROP COLUMN attendees;
                     ALTER TABLE meeting_lines DROP COLUMN heard;
                     ALTER TABLE meeting_lines DROP COLUMN edited_at;
                     ALTER TABLE meeting_note_chunks DROP COLUMN read_at;
                     ALTER TABLE meeting_recaps DROP COLUMN read_at;
                     ALTER TABLE messages DROP COLUMN sources;
                     DROP TABLE line_bookmarks",
                )
                .unwrap();
        }
        let db = Database::open(&path).unwrap();
        let c = db.connection();
        for (table, column) in [
            ("meetings", "recurrence"),
            ("series", "recurrence"),
            ("meetings", "attendees"),
            ("meeting_lines", "heard"),
            ("meeting_lines", "edited_at"),
            ("meeting_note_chunks", "read_at"),
            ("meeting_recaps", "read_at"),
            ("messages", "sources"),
            ("line_bookmarks", "line_id"),
        ] {
            let found: bool = c
                .query_row(
                    "SELECT COUNT(*) > 0 FROM pragma_table_info(?1) WHERE name = ?2",
                    [table, column],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(found, "{table}.{column}");
        }
        let indexed: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_index_list('series')
             WHERE name='idx_series_recurrence' AND \"unique\" AND partial)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(indexed);
        drop(db);
        Database::open(&path).unwrap();
    }

    #[test]
    fn document_columns_are_added_to_an_old_database() {
        let dir = std::env::temp_dir().join(format!("nm-doc-old-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("h.db");
        let db = Database::open(&path).unwrap();
        let candidate = repos::candidates::create(db.connection(), "Ada").unwrap();
        repos::candidates::add_document(
            db.connection(),
            &candidate.id,
            "cv",
            "cv.pdf",
            "old text",
            None,
            "",
        )
        .unwrap();
        db.connection()
            .execute_batch(
                "ALTER TABLE candidate_documents DROP COLUMN original;
                 ALTER TABLE candidate_documents DROP COLUMN mime",
            )
            .unwrap();
        drop(db);

        let db = Database::open(&path).unwrap();
        let documents = repos::candidates::documents(db.connection(), &candidate.id).unwrap();
        assert_eq!(documents[0].text, "old text");
        assert_eq!(documents[0].original, None);
        assert_eq!(documents[0].mime, "");
        drop(db);
        Database::open(&path).unwrap();
    }

    #[test]
    fn existing_meeting_item_gains_minor_with_default_zero() {
        let dir = std::env::temp_dir().join(format!("nm-minor-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("history.db");
        let db = Database::open(&path).unwrap();
        let c = db.connection();
        let meeting = meetings::start(c, "One", "", "en", None, Default::default()).unwrap();
        c.execute_batch("ALTER TABLE meeting_items DROP COLUMN minor; PRAGMA user_version = 2")
            .unwrap();
        c.execute(
            "INSERT INTO meeting_items (id,meeting_id,kind,text) VALUES ('old',?1,'action','Ship it')",
            [&meeting],
        ).unwrap();
        drop(db);

        let db = Database::open(&path).unwrap();
        let minor: i64 = db
            .connection()
            .query_row(
                "SELECT minor FROM meeting_items WHERE id='old'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(minor, 0);
    }

    #[test]
    fn old_recaps_are_indexed_on_open() {
        let dir = std::env::temp_dir().join(format!("nm-bf-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("h.db");
        let db = Database::open(&path).unwrap();
        let c = db.connection();
        let id = meetings::start(c, "t", "", "en", None, Default::default()).unwrap();
        c.execute("INSERT INTO meeting_recaps(meeting_id,status,content) VALUES (?1,'ready','ship the quokka release')", [&id]).unwrap();
        assert!(meetings::search(c, "quokka", 10).unwrap().is_empty());
        // Opened by a database from before the backfill marker existed.
        c.execute_batch("PRAGMA user_version = 0").unwrap();
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(
            meetings::search(db.connection(), "quokka", 10)
                .unwrap()
                .len(),
            1
        );
        drop(db);
        // A second open does not duplicate the row.
        let db = Database::open(&path).unwrap();
        let n: i64 = db
            .connection()
            .query_row("SELECT COUNT(*) FROM notes_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        // The backfill ran once: a row deleted now is not brought back by the next open.
        db.connection()
            .execute("DELETE FROM notes_fts", [])
            .unwrap();
        drop(db);
        let db = Database::open(&path).unwrap();
        assert!(
            meetings::search(db.connection(), "quokka", 10)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn legacy_recap_recovery_runs_once() {
        let dir = std::env::temp_dir().join(format!("nm-recap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("history.db");
        let db = Database::open(&path).unwrap();
        let c = db.connection();
        let mut ids = Vec::new();
        for (status, content, indexed) in [
            ("pending", "pending saved body", &["wrong body"][..]),
            ("ready", "ready saved body", &[][..]),
            ("failed", "", &["recovered otter", "recovered otter"][..]),
            ("failed", "", &["ambiguous quail", "ambiguous swan"][..]),
        ] {
            let id = meetings::start(c, "Review", "", "en", None, Default::default()).unwrap();
            let cutoff = (status != "ready").then_some("2026-01-01 10:00:00.001");
            c.execute(
                "INSERT INTO meeting_recaps(meeting_id,status,content,read_at) VALUES (?1,?2,?3,?4)",
                rusqlite::params![id, status, content, cutoff],
            ).unwrap();
            for body in indexed {
                c.execute(
                    "INSERT INTO notes_fts(meeting_id,body) VALUES (?1,?2)",
                    rusqlite::params![id, body],
                )
                .unwrap();
            }
            ids.push(id);
        }
        c.execute_batch("PRAGMA user_version=1").unwrap();
        drop(db);

        let db = Database::open(&path).unwrap();
        let c = db.connection();
        for (id, status, body) in [
            (&ids[0], "pending", "pending saved body"),
            (&ids[1], "ready", "ready saved body"),
            (&ids[2], "failed", "recovered otter"),
            (&ids[3], "failed", ""),
        ] {
            let recap = meetings::recap(c, id).unwrap().unwrap();
            assert_eq!(
                (recap.status.as_str(), recap.content.as_str(), recap.read_at),
                (status, body, None)
            );
            if !body.is_empty() {
                assert_eq!(meetings::search(c, body, 10).unwrap()[0].id, *id);
            }
        }
        for query in ["wrong body", "ambiguous quail", "ambiguous swan"] {
            assert!(meetings::search(c, query, 10).unwrap().is_empty());
        }
        let cutoff = meetings::begin_recap(c, &ids[2]).unwrap();
        meetings::finish_recap(c, &ids[2], Ok(("replacement", &cutoff))).unwrap();
        meetings::begin_recap(c, &ids[2]).unwrap();
        drop(db);
        let db = Database::open(&path).unwrap();
        let recap = meetings::recap(db.connection(), &ids[2]).unwrap().unwrap();
        assert_eq!(
            (recap.content.as_str(), recap.read_at.as_deref()),
            ("replacement", Some(cutoff.as_str()))
        );
    }

    #[test]
    fn fts5_works_in_the_encrypted_database() {
        let dir = std::env::temp_dir().join(format!("nm-fts-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let db = Database::open(dir.join("h.db")).unwrap();
        let c = db.connection();
        let id = meetings::start(c, "t", "", "en", None, Default::default()).unwrap();
        let cutoff = meetings::begin_recap(c, &id).unwrap();
        meetings::finish_recap(c, &id, Ok(("ship the zebra release", &cutoff))).unwrap();
        assert_eq!(meetings::search(c, "zebra", 10).unwrap().len(), 1);
    }

    #[test]
    fn old_history_gets_the_notes_hash_column() {
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/old-history");
        let dir = std::env::temp_dir().join(format!("nm-hash-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        for name in ["history.db", "history.db.key"] {
            std::fs::copy(Path::new(fixture).join(name), dir.join(name)).unwrap();
        }
        let db = Database::open(dir.join("history.db")).unwrap();
        let c = db.connection();
        let id = meetings::start(c, "t", "", "en", None, Default::default()).unwrap();
        assert_eq!(exports::notes_hash(c, &id).unwrap(), None);
        exports::set(c, &id, "/out").unwrap();
        assert_eq!(exports::notes_hash(c, &id).unwrap(), None);
        exports::set_notes_hash(c, &id, "abc").unwrap();
        assert_eq!(exports::notes_hash(c, &id).unwrap().as_deref(), Some("abc"));
        exports::set(c, &id, "/moved").unwrap();
        assert_eq!(exports::get(c, &id).unwrap().as_deref(), Some("/moved"));
        assert_eq!(exports::notes_hash(c, &id).unwrap().as_deref(), Some("abc"));
    }

    #[test]
    fn open_existing_reads_a_prepared_database() {
        let dir = std::env::temp_dir().join(format!("nm-existing-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("h.db");
        let id = {
            let db = Database::open(&path).unwrap();
            meetings::start(db.connection(), "Kept", "", "en", None, Default::default()).unwrap()
        };
        let db = Database::open_existing(&path).unwrap();
        let title: String = db
            .connection()
            .query_row("SELECT title FROM meetings WHERE id = ?1", [&id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(title, "Kept");
    }

    #[test]
    fn prepared_database_has_foreign_keys_and_prompts() {
        let db = Database::in_memory().unwrap();
        let enabled: i64 = db
            .connection()
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(enabled, 1);
        db.connection().execute_batch(schema::SCHEMA).unwrap();
        let prompts = settings::prompts(db.connection()).unwrap();
        assert_eq!(prompts.len(), 6);
    }
}
