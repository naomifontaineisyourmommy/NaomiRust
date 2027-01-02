//! Where long tracks were left (`Storage::Account::mediaLastPlaybackPosition`): played
//! again, they go on from there. Kept as `account:document=seconds` lines in
//! `data/positions.txt` (`positions-demo.txt` for the demo).

use std::collections::BTreeMap;
use std::sync::Mutex;

/// `kMinLengthForSavePositionMusic`, seconds.
const LONG: f64 = 20. * 60.;
/// So many are remembered.
const LIMIT: usize = 256;

type Key = (u32, i64);

/// The seconds, and how lately it was kept.
#[derive(Default)]
struct Kept {
    list: BTreeMap<Key, (u32, u64)>,
    last: u64,
}

impl Kept {
    fn read(text: &str) -> Self {
        let mut kept = Self::default();
        for line in text.lines() {
            let parsed = line.split_once('=').and_then(|(key, seconds)| {
                let (account, doc) = key.split_once(':')?;
                let key = (account.parse().ok()?, doc.parse().ok()?);
                Some((key, seconds.trim().parse().ok()?))
            });
            if let Some((key, seconds)) = parsed {
                kept.set(key, seconds);
            }
        }
        kept
    }

    /// The oldest first: they are forgotten first.
    fn write(&self) -> String {
        let mut list: Vec<_> = self.list.iter().collect();
        list.sort_by_key(|(_, (_, at))| *at);
        let line = |((account, doc), (seconds, _)): &(&Key, &(u32, u64))| {
            format!("{account}:{doc}={seconds}\n")
        };
        list.iter().map(line).collect()
    }

    /// Whether anything changed. Zero forgets it.
    fn set(&mut self, key: Key, seconds: u32) -> bool {
        if seconds == 0 {
            return self.list.remove(&key).is_some();
        }
        self.last += 1;
        let was = self.list.insert(key, (seconds, self.last));
        if self.list.len() > LIMIT
            && let Some(oldest) = (self.list.iter())
                .min_by_key(|(_, (_, at))| *at)
                .map(|(key, _)| *key)
        {
            self.list.remove(&oldest);
        }
        was.is_none_or(|(s, _)| s != seconds)
    }
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    crate::data_dir().join(if crate::device_settings::demo() {
        "positions-demo.txt"
    } else {
        "positions.txt"
    })
}

fn with<R>(action: impl FnOnce(&mut Kept) -> R) -> R {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept
        .get_or_insert_with(|| Kept::read(&std::fs::read_to_string(path()).unwrap_or_default()));
    action(kept)
}

/// What is worth keeping of a track left there (`SaveLastPlaybackPosition`).
fn worth(position: f64, length: f64, stopped: bool) -> u32 {
    if stopped || length < LONG {
        0
    } else {
        position.max(0.) as u32
    }
}

/// The track is left, or may be.
pub fn keep(key: Key, (position, length): (f64, f64), stopped: bool) {
    with(|kept| {
        if kept.set(key, worth(position, length, stopped))
            && let Err(e) = tdr_api::write_atomic(&path(), kept.write().as_bytes())
        {
            tracing::warn!("positions: {e}");
        }
    });
}

/// Where to begin it, seconds.
pub fn of(key: Key) -> f64 {
    with(|kept| kept.list.get(&key).map_or(0., |(s, _)| f64::from(*s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_long_tracks() {
        assert_eq!(worth(100.7, 3_600., false), 100);
        assert_eq!(worth(100., 300., false), 0);
        assert_eq!(worth(3_600., 3_600., true), 0);
    }

    #[test]
    fn kept_and_read_again() {
        let mut kept = Kept::read("1:77=100\nbroken\n2:-5=x\n2:-5=300\n");
        assert!(kept.set((1, 77), 200));
        assert!(!kept.set((1, 77), 200));
        // The last one kept is the last one written.
        assert_eq!(kept.write(), "2:-5=300\n1:77=200\n");
        assert!(kept.set((2, -5), 0));
        assert!(!kept.set((2, -5), 0));
        for doc in 0..300 {
            kept.set((1, 1_000 + doc), 5);
        }
        assert_eq!(kept.list.len(), LIMIT);
        assert!(!kept.list.contains_key(&(1, 77)));
    }
}
