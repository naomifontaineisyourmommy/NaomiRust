//! An account's file cache, which (with "Share files between accounts") also
//! looks into the caches of the other accounts before anything is downloaded.
//! Nothing is copied: a file stays where it was downloaded. The other caches
//! are opened for each look and closed again, so that a logout can delete them.

use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};

use tdr_data::tdr_storage::{FileCache, FileCacheConfig};

pub struct Files {
    own: FileCache,
    dir: PathBuf,
    base: PathBuf,
}

impl Files {
    /// The cache in `dir`; the accounts are in `base` (`accounts::paths`).
    pub fn open(dir: &Path, base: &Path) -> tdr_data::tdr_storage::Result<Self> {
        Ok(Self {
            own: FileCache::open(dir, FileCacheConfig::default())?,
            dir: dir.to_path_buf(),
            base: base.to_path_buf(),
        })
    }

    fn others(&self) -> Vec<PathBuf> {
        let mut dirs = vec![self.base.join("files")];
        if let Ok(accounts) = std::fs::read_dir(self.base.join("accounts")) {
            dirs.extend(accounts.flatten().map(|a| a.path().join("files")));
        }
        dirs.retain(|d| *d != self.dir && d.join("index.sqlite").exists());
        dirs
    }

    fn in_others<T>(&self, look: impl Fn(&mut FileCache) -> Option<T>) -> Option<T> {
        if !crate::app_settings::share_files() {
            return None;
        }
        self.others()
            .iter()
            .filter_map(|dir| FileCache::open_read_only(dir).ok())
            .find_map(|mut cache| look(&mut cache))
    }

    pub fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        let own = self.own.get(key).ok().flatten();
        own.or_else(|| self.in_others(|c| c.get(key).ok().flatten()))
    }

    pub fn contains(&self, key: &str) -> bool {
        self.own.contains(key).unwrap_or(false)
            || self
                .in_others(|c| c.contains(key).unwrap_or(false).then_some(()))
                .is_some()
    }
}

impl Deref for Files {
    type Target = FileCache;
    fn deref(&self) -> &FileCache {
        &self.own
    }
}

impl DerefMut for Files {
    fn deref_mut(&mut self) -> &mut FileCache {
        &mut self.own
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_into_the_other_accounts() {
        let base = std::env::temp_dir().join(format!("tdr-files-shared-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let second = base.join("accounts").join("2").join("files");
        let mut one = Files::open(&base.join("files"), &base).unwrap();
        let mut two = Files::open(&second, &base).unwrap();
        one.put("photo:1:y", b"one").unwrap();
        two.put("doc:2", &[7; 200_000]).unwrap();
        assert_eq!(two.get("photo:1:y").as_deref(), Some(&b"one"[..]));
        assert!(one.contains("doc:2") && !one.contains("doc:3"));
        assert_eq!(one.get("doc:2").map(|b| b.len()), Some(200_000));
        // Nothing was copied, and nothing holds the other's files.
        assert_eq!(one.stats().unwrap().files, 1);
        drop(two);
        std::fs::remove_dir_all(&second).unwrap();
        assert_eq!(one.get("doc:2"), None);
        drop(one);
        let _ = std::fs::remove_dir_all(&base);
    }
}
