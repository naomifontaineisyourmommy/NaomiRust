//! What an account downloaded to the downloads folder: where each file is
//! (tdesktop's `writeFileLocation`), and the Downloads list
//! (`DownloadManager::serializator`). Kept beside the cache, not in it: a reset
//! of the cache must not forget the files on disk.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{PeerKey, PeerKind, Result};

/// A file of the downloads folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFile {
    pub path: PathBuf,
    pub size: u64,
}

impl SavedFile {
    /// The file is still there as it was saved (`FileLocation::check`).
    pub fn exists(&self) -> bool {
        std::fs::metadata(&self.path).is_ok_and(|m| m.is_file() && m.len() == self.size)
    }
}

/// A row of the Downloads list (`DownloadedId`).
#[derive(Debug, Clone, PartialEq)]
pub struct DownloadRow {
    /// When it was started, ms (`computeNextStartDate`: unique, the order).
    pub started: i64,
    /// The file's key in the file cache (`doc:<id>`).
    pub key: String,
    pub path: PathBuf,
    pub size: u64,
    pub peer: PeerKey,
    pub msg_id: i32,
    /// The message as it was, with its layer (`Storage`'s blobs).
    pub raw: Option<(i32, Vec<u8>)>,
}

pub struct DownloadStore {
    conn: Connection,
}

impl DownloadStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS files (
                 key  TEXT PRIMARY KEY,
                 path TEXT NOT NULL,
                 size INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS parts (path TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS list (
                 started   INTEGER PRIMARY KEY,
                 key       TEXT NOT NULL,
                 path      TEXT NOT NULL,
                 size      INTEGER NOT NULL,
                 peer_kind INTEGER NOT NULL,
                 peer_id   INTEGER NOT NULL,
                 msg_id    INTEGER NOT NULL,
                 layer     INTEGER,
                 raw       BLOB
             );",
        )?;
        Ok(Self { conn })
    }

    pub fn file(&self, key: &str) -> Result<Option<SavedFile>> {
        self.conn
            .prepare_cached("SELECT path, size FROM files WHERE key = ?1")?
            .query_row([key], |r| {
                Ok(SavedFile {
                    path: PathBuf::from(r.get::<_, String>(0)?),
                    size: r.get::<_, i64>(1)? as u64,
                })
            })
            .optional()
    }

    pub fn put_file(&self, key: &str, file: &SavedFile) -> Result<()> {
        self.conn
            .prepare_cached("INSERT OR REPLACE INTO files (key, path, size) VALUES (?1, ?2, ?3)")?
            .execute(params![key, file.path.to_string_lossy(), file.size as i64])?;
        Ok(())
    }

    /// A file being written: removed at the next start if the app dies.
    pub fn put_part(&self, path: &Path) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO parts (path) VALUES (?1)",
            [path.to_string_lossy()],
        )?;
        Ok(())
    }

    pub fn remove_part(&self, path: &Path) -> Result<()> {
        self.conn.execute(
            "DELETE FROM parts WHERE path = ?1",
            [path.to_string_lossy()],
        )?;
        Ok(())
    }

    /// Files left half written by the last run; forgotten here.
    pub fn take_parts(&self) -> Result<Vec<PathBuf>> {
        let parts = self
            .conn
            .prepare("SELECT path FROM parts")?
            .query_map([], |r| r.get::<_, String>(0))?
            .map(|p| p.map(PathBuf::from))
            .collect::<Result<Vec<_>>>()?;
        self.conn.execute("DELETE FROM parts", [])?;
        Ok(parts)
    }

    /// Adds a row; an older row of the same message and file goes.
    pub fn add(&self, row: &DownloadRow) -> Result<()> {
        let kind = row.peer.kind as i64;
        self.conn.execute(
            "DELETE FROM list WHERE key = ?1 AND peer_kind = ?2 AND peer_id = ?3 AND msg_id = ?4",
            params![row.key, kind, row.peer.id, row.msg_id],
        )?;
        self.conn.execute(
            "INSERT OR REPLACE INTO list
                 (started, key, path, size, peer_kind, peer_id, msg_id, layer, raw)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                row.started,
                row.key,
                row.path.to_string_lossy(),
                row.size as i64,
                kind,
                row.peer.id,
                row.msg_id,
                row.raw.as_ref().map(|r| r.0),
                row.raw.as_ref().map(|r| &r.1),
            ],
        )?;
        Ok(())
    }

    pub fn remove(&self, started: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM list WHERE started = ?1", [started])?;
        Ok(())
    }

    /// The Downloads list, the newest first.
    pub fn list(&self) -> Result<Vec<DownloadRow>> {
        self.conn
            .prepare(
                "SELECT started, key, path, size, peer_kind, peer_id, msg_id, layer, raw
                 FROM list ORDER BY started DESC",
            )?
            .query_map([], |r| {
                let layer: Option<i32> = r.get(7)?;
                let raw: Option<Vec<u8>> = r.get(8)?;
                Ok(DownloadRow {
                    started: r.get(0)?,
                    key: r.get(1)?,
                    path: PathBuf::from(r.get::<_, String>(2)?),
                    size: r.get::<_, i64>(3)? as u64,
                    peer: PeerKey {
                        kind: match r.get::<_, i64>(4)? {
                            k if k == PeerKind::User as i64 => PeerKind::User,
                            k if k == PeerKind::Chat as i64 => PeerKind::Chat,
                            _ => PeerKind::Channel,
                        },
                        id: r.get(5)?,
                    },
                    msg_id: r.get(6)?,
                    raw: layer.zip(raw),
                })
            })?
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_files_and_the_list() {
        let s = DownloadStore::open_in_memory().unwrap();
        let file = SavedFile {
            path: "C:/a/b.zip".into(),
            size: 5_000_000_000,
        };
        s.put_file("doc:1", &file).unwrap();
        assert_eq!(s.file("doc:1").unwrap(), Some(file));
        assert_eq!(s.file("doc:2").unwrap(), None);
        let row = |started, msg_id| DownloadRow {
            started,
            key: "doc:1".into(),
            path: "C:/a/b.zip".into(),
            size: 7,
            peer: PeerKey::channel(9),
            msg_id,
            raw: Some((237, vec![1, 2])),
        };
        s.add(&row(1, 10)).unwrap();
        s.add(&row(2, 11)).unwrap();
        // The same message again: one row, at its new place.
        s.add(&row(3, 10)).unwrap();
        assert_eq!(s.list().unwrap(), vec![row(3, 10), row(2, 11)]);
        s.remove(3).unwrap();
        assert_eq!(s.list().unwrap().len(), 1);
    }

    #[test]
    fn parts_are_taken_once() {
        let s = DownloadStore::open_in_memory().unwrap();
        s.put_part(Path::new("a.part")).unwrap();
        s.put_part(Path::new("b.part")).unwrap();
        s.remove_part(Path::new("a.part")).unwrap();
        assert_eq!(s.take_parts().unwrap(), vec![PathBuf::from("b.part")]);
        assert!(s.take_parts().unwrap().is_empty());
    }
}
