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

/// An account's Downloads list, and where its saved files are. A second
/// database tells what all accounts saved (they save to one folder): a file
/// one of them saved is on the disk for the others too, also after a logout.
/// Both are always written, so sharing can be switched at any time.
pub struct DownloadStore {
    conn: Connection,
    /// The files saved by any account.
    shared: Option<Connection>,
}

const FILES_TABLE: &str = "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS files (
                 key  TEXT PRIMARY KEY,
                 path TEXT NOT NULL,
                 size INTEGER NOT NULL
             );";

impl DownloadStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    /// The account's database at `path`, the files saved by any account at
    /// `shared` (told there what the account saved before it existed).
    pub fn open_shared(path: impl AsRef<Path>, shared: impl AsRef<Path>) -> Result<Self> {
        let mut store = Self::open(path)?;
        let conn = Connection::open(shared)?;
        conn.execute_batch(FILES_TABLE)?;
        store.shared = Some(conn);
        for (key, file) in Self::files_of(&store.conn)? {
            store.share(&key, &file)?;
        }
        Ok(store)
    }

    /// Tells the other accounts of a file; of two copies the one known first
    /// counts while it is on the disk.
    fn share(&self, key: &str, file: &SavedFile) -> Result<()> {
        let Some(shared) = &self.shared else {
            return Ok(());
        };
        let known = Self::file_of(shared, key)?;
        if known.is_none_or(|k| k != *file && !k.exists()) {
            Self::put_to(shared, key, file)?;
        }
        Ok(())
    }

    /// Every saved file of the account, or of all of them.
    pub fn files(&self, all: bool) -> Result<Vec<(String, SavedFile)>> {
        Self::files_of(self.shared.as_ref().filter(|_| all).unwrap_or(&self.conn))
    }

    fn files_of(conn: &Connection) -> Result<Vec<(String, SavedFile)>> {
        conn.prepare("SELECT key, path, size FROM files")?
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    SavedFile {
                        path: PathBuf::from(r.get::<_, String>(1)?),
                        size: r.get::<_, i64>(2)? as u64,
                    },
                ))
            })?
            .collect()
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(FILES_TABLE)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS parts (path TEXT PRIMARY KEY);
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
        Ok(Self { conn, shared: None })
    }

    /// Where the account saved the file.
    pub fn file(&self, key: &str) -> Result<Option<SavedFile>> {
        Self::file_of(&self.conn, key)
    }

    /// Where any account saved it.
    pub fn shared_file(&self, key: &str) -> Result<Option<SavedFile>> {
        match &self.shared {
            Some(shared) => Self::file_of(shared, key),
            None => Ok(None),
        }
    }

    fn file_of(conn: &Connection, key: &str) -> Result<Option<SavedFile>> {
        conn.prepare_cached("SELECT path, size FROM files WHERE key = ?1")?
            .query_row([key], |r| {
                Ok(SavedFile {
                    path: PathBuf::from(r.get::<_, String>(0)?),
                    size: r.get::<_, i64>(1)? as u64,
                })
            })
            .optional()
    }

    pub fn put_file(&self, key: &str, file: &SavedFile) -> Result<()> {
        Self::put_to(&self.conn, key, file)?;
        self.share(key, file)
    }

    fn put_to(conn: &Connection, key: &str, file: &SavedFile) -> Result<()> {
        conn.prepare_cached("INSERT OR REPLACE INTO files (key, path, size) VALUES (?1, ?2, ?3)")?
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
    fn accounts_share_the_saved_files() {
        let dir = std::env::temp_dir().join(format!("tdr-saved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let on_disk = SavedFile {
            path: dir.join("a.jpg"),
            size: 3,
        };
        std::fs::write(&on_disk.path, b"one").unwrap();
        let gone = SavedFile {
            path: dir.join("gone.jpg"),
            size: 3,
        };
        // Two accounts of the version before: each with its own files.
        let (one, two, saved) = (dir.join("1.db"), dir.join("2.db"), dir.join("s.db"));
        let old = DownloadStore::open(&one).unwrap();
        old.put_file("photo:1:y", &gone).unwrap();
        old.put_file("doc:1", &gone).unwrap();
        drop(old);
        let old = DownloadStore::open(&two).unwrap();
        old.put_file("photo:1:y", &on_disk).unwrap();
        drop(old);
        let first = DownloadStore::open_shared(&one, &saved).unwrap();
        let second = DownloadStore::open_shared(&two, &saved).unwrap();
        // Of two copies the one on the disk is shared.
        let shared = |s: &DownloadStore, key: &str| s.shared_file(key).unwrap();
        assert_eq!(first.file("photo:1:y").unwrap(), Some(gone.clone()));
        assert_eq!(shared(&first, "photo:1:y"), Some(on_disk.clone()));
        assert_eq!(second.file("doc:1").unwrap(), None);
        assert_eq!(shared(&second, "doc:1"), Some(gone.clone()));
        first.put_file("doc:2", &on_disk).unwrap();
        assert_eq!(shared(&second, "doc:2"), Some(on_disk.clone()));
        // A second copy doesn't replace the first.
        second.put_file("doc:2", &gone).unwrap();
        assert_eq!(shared(&first, "doc:2"), Some(on_disk));
        assert_eq!(second.files(true).unwrap().len(), 3);
        assert_eq!(second.files(false).unwrap().len(), 2);
        drop((first, second));
        let _ = std::fs::remove_dir_all(&dir);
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
