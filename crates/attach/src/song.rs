//! Music: its length, title, performer and cover (`FFMpegAttributesReader`).

use std::fs::File;

use image::DynamicImage;
use symphonia::core::common::Limit;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataContainer, MetadataOptions, StandardTag};

use crate::photo;

/// A larger cover isn't read.
const MAX_COVER: usize = 32 * 1024 * 1024;

pub struct Song {
    pub duration_ms: u64,
    pub title: String,
    pub performer: String,
    pub cover: Option<DynamicImage>,
}

#[derive(Default)]
struct Tags {
    title: Option<String>,
    artist: Option<String>,
    performer: Option<String>,
    album_artist: Option<String>,
    cover: Option<DynamicImage>,
}

impl Tags {
    fn take(&mut self, from: &MetadataContainer) {
        for tag in &from.tags {
            let (to, value) = match &tag.std {
                Some(StandardTag::TrackTitle(v)) => (&mut self.title, v),
                Some(StandardTag::Artist(v)) => (&mut self.artist, v),
                Some(StandardTag::Performer(v)) => (&mut self.performer, v),
                Some(StandardTag::AlbumArtist(v)) => (&mut self.album_artist, v),
                _ => continue,
            };
            let value = value.trim();
            if to.is_none() && !value.is_empty() {
                *to = Some(value.to_string());
            }
        }
        for visual in &from.visuals {
            if self.cover.is_none() {
                self.cover = photo::read(&visual.data)
                    .map(|p| p.image)
                    .filter(|i| photo::valid_dimensions(i.width(), i.height()));
            }
        }
    }
}

/// `None`: not music, whatever the file is called.
pub fn read(file: File) -> Option<Song> {
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let options = MetadataOptions::default().limit_visual_bytes(Limit::Maximum(MAX_COVER));
    let mut format = symphonia::default::get_probe()
        .probe(&Hint::new(), stream, Default::default(), options)
        .map_err(|e| tracing::debug!("not music: {e}"))
        .ok()?;
    let moving = |t: &symphonia::core::formats::Track| {
        t.codec_params.as_ref().is_some_and(|p| p.video().is_some())
    };
    if format.tracks().iter().any(moving) {
        return None;
    }
    let track = format.default_track(TrackType::Audio)?;
    let params = track.codec_params.as_ref().and_then(|p| p.audio())?;
    let time_base = track.time_base.or_else(|| {
        let rate = params.sample_rate?;
        symphonia::core::units::TimeBase::try_from_recip(rate)
    })?;
    let duration = time_base.calc_duration(track.duration?)?.as_secs_f64();
    let duration_ms = (duration * 1000.).round() as u64;
    if duration_ms == 0 {
        return None;
    }
    let mut tags = Tags::default();
    let mut metadata = format.metadata();
    loop {
        if let Some(revision) = metadata.current() {
            for track in &revision.per_track {
                tags.take(&track.metadata);
            }
            tags.take(&revision.media);
        }
        if metadata.pop().is_none() {
            break;
        }
    }
    Some(Song {
        duration_ms,
        title: tags.title.unwrap_or_default(),
        performer: (tags.artist)
            .or(tags.performer)
            .or(tags.album_artist)
            .unwrap_or_default(),
        cover: tags.cover,
    })
}
