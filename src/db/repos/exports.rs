//! The most recent folder used to export each meeting.

use rusqlite::{Connection, OptionalExtension, params};

use crate::core::export::Ownership;
use crate::db::{DbError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedExport {
    pub dir: String,
    pub notes_sha256: Option<String>,
    pub write_id: Option<String>,
    pub ownership: Option<Ownership>,
}

/// Read the path and its ownership version together for confirmation and revalidation.
pub fn tracked(connection: &Connection, meeting_id: &str) -> Result<Option<TrackedExport>> {
    let row = connection
        .query_row(
            "SELECT dir, notes_sha256, write_id, ownership FROM meeting_exports WHERE meeting_id = ?1",
            [meeting_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get::<_, Option<String>>(3)?)),
        )
        .optional()?;
    row.map(|(dir, notes_sha256, write_id, ownership)| {
        Ok(TrackedExport {
            dir,
            notes_sha256,
            write_id,
            ownership: ownership
                .map(|value| serde_json::from_str(&value))
                .transpose()
                .map_err(|_| DbError::Storage("Invalid meeting export ownership"))?,
        })
    })
    .transpose()
}

/// Remember the destination before writing. Keep any published evidence for the same directory.
pub fn begin_write(connection: &Connection, meeting_id: &str, dir: &str) -> Result<String> {
    let write_id = uuid::Uuid::new_v4().to_string();
    connection.execute(
        "INSERT INTO meeting_exports (meeting_id, dir, write_id) VALUES (?1, ?2, ?3)
         ON CONFLICT(meeting_id) DO UPDATE SET dir = excluded.dir, write_id = excluded.write_id,
             notes_sha256 = CASE WHEN meeting_exports.dir = excluded.dir THEN meeting_exports.notes_sha256 END,
             ownership = CASE WHEN meeting_exports.dir = excluded.dir THEN meeting_exports.ownership END",
        params![meeting_id, dir, write_id],
    )?;
    Ok(write_id)
}

/// Publish only to the pending write that produced this ownership.
pub fn publish(
    connection: &Connection,
    meeting_id: &str,
    write_id: &str,
    ownership: &Ownership,
) -> Result<()> {
    if ownership.meeting_id() != meeting_id {
        return Err(DbError::Storage(
            "Meeting export ownership belongs to another meeting",
        ));
    }
    let json = serde_json::to_string(ownership)
        .map_err(|_| DbError::Storage("Could not encode meeting export ownership"))?;
    let changed = connection.execute(
        "UPDATE meeting_exports SET notes_sha256 = ?3, ownership = ?4
         WHERE meeting_id = ?1 AND write_id = ?2",
        params![meeting_id, write_id, ownership.notes_hash(), json],
    )?;
    if changed != 1 {
        return Err(DbError::Storage("Meeting export write was superseded"));
    }
    Ok(())
}

pub fn get(connection: &Connection, meeting_id: &str) -> Result<Option<String>> {
    Ok(connection
        .query_row(
            "SELECT dir FROM meeting_exports WHERE meeting_id = ?1",
            [meeting_id],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn set(connection: &Connection, meeting_id: &str, dir: &str) -> Result<()> {
    connection.execute(
        "INSERT INTO meeting_exports (meeting_id, dir) VALUES (?1, ?2)
         ON CONFLICT(meeting_id) DO UPDATE SET dir = excluded.dir, write_id = NULL, ownership = NULL",
        params![meeting_id, dir],
    )?;
    Ok(())
}

pub fn notes_hash(connection: &Connection, meeting_id: &str) -> Result<Option<String>> {
    Ok(connection
        .query_row(
            "SELECT notes_sha256 FROM meeting_exports WHERE meeting_id = ?1",
            [meeting_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

pub fn set_notes_hash(connection: &Connection, meeting_id: &str, hash: &str) -> Result<()> {
    connection.execute(
        "UPDATE meeting_exports SET notes_sha256 = ?2, write_id = NULL, ownership = NULL
         WHERE meeting_id = ?1",
        params![meeting_id, hash],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Database, meetings};

    #[test]
    fn round_trip_updates_and_cascades_on_delete() {
        let db = Database::in_memory().unwrap();
        let connection = db.connection();
        let meeting =
            meetings::start(connection, "Call", "", "en", None, Default::default()).unwrap();
        assert_eq!(get(connection, &meeting).unwrap(), None);
        set(connection, &meeting, "/first").unwrap();
        assert_eq!(
            get(connection, &meeting).unwrap().as_deref(),
            Some("/first")
        );
        set(connection, &meeting, "/second").unwrap();
        assert_eq!(
            get(connection, &meeting).unwrap().as_deref(),
            Some("/second")
        );
        meetings::delete(connection, &meeting).unwrap();
        assert_eq!(get(connection, &meeting).unwrap(), None);
    }
}
