//! The recognizer's files (`DictationModels` / `ChatInputDictationModels`):
//! a language pack (.tzf) and Silero VAD, downloaded once gzipped from the
//! public tinyasr repository at the commit our library is built from (the
//! same files Telegram's servers hand out, `messages.getTranscriptionModels`,
//! not in our layer yet), unpacked to a temporary file and renamed, with the
//! commit written beside each.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The tinyasr commit of `Cargo.toml`: its models fit this library.
pub const COMMIT: &str = "5144cc9dc6251fc6f451d59f3431e1664ab07fc3";
const BASE: &str = "https://raw.githubusercontent.com/dkaraush/tinyasr";

/// Silero VAD, which every pack needs.
pub const VAD: &str = "silero_vad.onnx";

/// The packs and their languages (`models/*.tzf.gz`).
pub const PACKS: &[(&str, &[&str])] = &[
    ("en-ru-uk", &["en", "ru", "uk"]),
    ("en-es-it-pt", &["es", "it", "pt"]),
    ("fr-de", &["fr", "de"]),
    ("uz", &["uz"]),
    ("en-fa", &["fa"]),
    ("en-km", &["km"]),
    ("ar", &["ar"]),
    ("id-ms", &["id", "ms"]),
    ("hi-mr-ur", &["hi", "mr", "ur"]),
    ("tr-az", &["tr", "az"]),
    ("zh", &["zh"]),
];

/// The pack for a language (two-letter code); English, Russian and
/// Ukrainian otherwise.
pub fn pack_for(lang: &str) -> &'static str {
    let lang = lang.get(..2).unwrap_or(lang).to_ascii_lowercase();
    PACKS
        .iter()
        .find(|(_, langs)| langs.contains(&lang.as_str()))
        .map_or("en-ru-uk", |(pack, _)| pack)
}

/// A pack's file name.
pub fn pack_file(pack: &str) -> String {
    format!("{pack}.tzf")
}

fn version_file(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.version"))
}

/// The file is here, from our commit.
pub fn ready(dir: &Path, name: &str) -> bool {
    dir.join(name).is_file()
        && std::fs::read_to_string(version_file(dir, name)).is_ok_and(|v| v.trim() == COMMIT)
}

/// Downloads what is missing or from another commit; `progress(name, bytes)`
/// as it goes. Old files stay until their new copy is complete.
pub fn ensure(
    dir: &Path,
    names: &[String],
    progress: &mut dyn FnMut(&str, u64),
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for name in names {
        if ready(dir, name) {
            continue;
        }
        tracing::info!("speech model {name}: downloading");
        download(dir, name, progress)?;
        tracing::info!("speech model {name}: ready");
    }
    Ok(())
}

fn download(dir: &Path, name: &str, progress: &mut dyn FnMut(&str, u64)) -> Result<(), String> {
    let url = format!("{BASE}/{COMMIT}/models/{name}.gz");
    let response = ureq::get(&url)
        .header("User-Agent", "NaomiRust-Desktop")
        .call()
        .map_err(|e| format!("{url}: {e}"))?;
    let body = response
        .into_body()
        .into_with_config()
        .limit(512 * 1024 * 1024)
        .reader();
    // Counted as it comes, then unzipped (`1f 8b`: gzip; raw bytes else).
    let mut counted = Counted {
        inner: body,
        read: 0,
        name,
        progress,
    };
    let mut magic = [0u8; 2];
    counted
        .read_exact(&mut magic)
        .map_err(|e| format!("{name}: {e}"))?;
    let chained = std::io::Cursor::new(magic).chain(counted);
    let mut reader: Box<dyn Read> = if magic == [0x1f, 0x8b] {
        Box::new(flate2::read::GzDecoder::new(chained))
    } else {
        Box::new(chained)
    };
    let part = dir.join(format!("{name}.part"));
    let mut file = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    std::io::copy(&mut reader, &mut file).map_err(|e| format!("{name}: {e}"))?;
    file.flush().map_err(|e| format!("{name}: {e}"))?;
    file.sync_all().map_err(|e| format!("{name}: {e}"))?;
    drop(file);
    let dest = dir.join(name);
    std::fs::rename(&part, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    std::fs::write(version_file(dir, name), COMMIT).map_err(|e| format!("{name}: {e}"))?;
    Ok(())
}

struct Counted<'a, R> {
    inner: R,
    read: u64,
    name: &'a str,
    progress: &'a mut dyn FnMut(&str, u64),
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        (self.progress)(self.name, self.read);
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_by_language() {
        assert_eq!(pack_for("ru"), "en-ru-uk");
        assert_eq!(pack_for("de-AT"), "fr-de");
        assert_eq!(pack_for("PT"), "en-es-it-pt");
        assert_eq!(pack_for("ja"), "en-ru-uk");
    }
}
