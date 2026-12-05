//! The server side of on-device speech recognition (tdesktop's
//! `Speech::Catalog` and `Speech::Store` requests): the list of models
//! (`messages.getTranscriptionModels`), the app config's `speech_to_text`
//! gate, and a model's document downloaded to a file part by part.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use tdr_api::Client;
use tdr_tl::{Serializable, enums, functions, types};

use crate::media::DOWNLOAD_PART;
use crate::{Error, Result};

/// `messages.getTranscriptionModels` for our library's `version`, as the TL
/// blob of the vector (kept in the list cache) and its entries.
pub async fn transcription_models(
    client: &Client,
    version: i32,
) -> Result<(Vec<u8>, Vec<enums::TranscriptionModel>)> {
    let list = client
        .invoke(&functions::messages::GetTranscriptionModels { version })
        .await?;
    Ok((list.to_bytes(), list))
}

/// One listed model: its language codes, its document and its version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedModel {
    pub codes: Vec<String>,
    pub id: i64,
    pub access_hash: i64,
    pub file_reference: Vec<u8>,
    pub size: i64,
    pub dc_id: i32,
    pub version: i32,
}

/// `ListedEntries`: the models with a document.
pub fn listed_models(list: &[enums::TranscriptionModel]) -> Vec<ListedModel> {
    list.iter()
        .filter_map(|model| {
            let enums::TranscriptionModel::TranscriptionModel(m) = model;
            let enums::Document::Document(d) = &m.document else {
                return None;
            };
            Some(ListedModel {
                codes: m.languages.clone(),
                id: d.id,
                access_hash: d.access_hash,
                file_reference: d.file_reference.to_vec(),
                size: d.size,
                dc_id: d.dc_id,
                version: m.version,
            })
        })
        .collect()
}

/// The cached blob back as models (`None`: malformed).
pub fn parse_models(blob: &[u8]) -> Option<Vec<enums::TranscriptionModel>> {
    use tdr_tl::Deserializable;
    let bytes = tdr_tl::Bytes::copy_from_slice(blob);
    Vec::<enums::TranscriptionModel>::from_bytes(&bytes).ok()
}

/// The app config's `speech_to_text` (`AppConfig::speechToText`): "enabled"
/// when the key is missing, empty when it is not a string.
pub async fn speech_to_text(client: &Client) -> Result<String> {
    let config = client
        .invoke(&functions::help::GetAppConfig { hash: 0 })
        .await?;
    let enums::help::AppConfig::AppConfig(config) = config else {
        return Ok("enabled".into());
    };
    let enums::JSONValue::JsonObject(object) = &config.config else {
        return Ok("enabled".into());
    };
    let value = object.value.iter().find_map(|entry| {
        let enums::JSONObjectValue::JsonObjectValue(entry) = entry;
        (entry.key == "speech_to_text").then_some(&entry.value)
    });
    Ok(match value {
        None => "enabled".into(),
        Some(enums::JSONValue::JsonString(s)) => s.value.clone(),
        Some(_) => String::new(),
    })
}

/// How many parts are asked for at once.
const PARTS_IN_FLIGHT: usize = 4;

/// Downloads a model's document to `path` (`FileLoader` with
/// `LoadToFileOnly`): `progress(bytes so far)` after each part, `cancel`
/// checked between them. The file is removed when it fails.
pub async fn download_model(
    client: &Client,
    model: &ListedModel,
    path: &Path,
    progress: &mut (dyn FnMut(i64) + Send),
    cancel: &AtomicBool,
) -> Result<()> {
    let result = download_to(client, model, path, progress, cancel).await;
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

async fn download_to(
    client: &Client,
    model: &ListedModel,
    path: &Path,
    progress: &mut (dyn FnMut(i64) + Send),
    cancel: &AtomicBool,
) -> Result<()> {
    let io = Error::Io;
    let mut file = std::fs::File::create(path).map_err(io)?;
    let location: enums::InputFileLocation = types::InputDocumentFileLocation {
        id: model.id,
        access_hash: model.access_hash,
        file_reference: tdr_tl::Bytes::copy_from_slice(&model.file_reference),
        thumb_size: String::new(),
    }
    .into();
    let part = |offset: usize| {
        let request = functions::upload::GetFile {
            precise: false,
            cdn_supported: false,
            location: location.clone(),
            offset: offset as i64,
            limit: DOWNLOAD_PART as i32,
        };
        async move {
            match client.invoke_in(model.dc_id, &request).await? {
                enums::upload::File::File(part) => Ok::<_, Error>(part.bytes.to_vec()),
                _ => Err(Error::Unsupported("CDN file")),
            }
        }
    };
    let size = model.size.max(0) as usize;
    let mut offset = 0usize;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Unsupported("cancelled"));
        }
        // A window of parts, written in order.
        let offsets: Vec<usize> = (0..PARTS_IN_FLIGHT)
            .map(|i| offset + i * DOWNLOAD_PART)
            .filter(|&at| at == offset || at < size)
            .collect();
        let mut parts = Vec::with_capacity(offsets.len());
        for at in &offsets {
            parts.push(part(*at));
        }
        let results = join_all(parts).await;
        for bytes in results {
            let bytes = bytes?;
            let last = bytes.len() < DOWNLOAD_PART;
            file.write_all(&bytes).map_err(io)?;
            offset += bytes.len();
            progress(offset as i64);
            if last {
                file.flush().map_err(io)?;
                file.sync_all().map_err(io)?;
                return Ok(());
            }
        }
    }
}

/// The futures run together, their results in order.
async fn join_all<F: std::future::Future>(futures: Vec<F>) -> Vec<F::Output> {
    let mut futures: Vec<_> = futures.into_iter().map(Box::pin).collect();
    let mut out: Vec<Option<F::Output>> = futures.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut pending = false;
        for (i, f) in futures.iter_mut().enumerate() {
            if out[i].is_none() {
                match f.as_mut().poll(cx) {
                    std::task::Poll::Ready(v) => out[i] = Some(v),
                    std::task::Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    out.into_iter().flatten().collect()
}
