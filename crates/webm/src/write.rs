//! Writing MP4 (H.264 video, AAC sound) with Media Foundation's sink writer:
//! round video messages (tdesktop's `RoundVideoRecorder` encodes them with
//! FFmpeg: libopenh264 at 1 Mbps, AAC at 64 kbps, 400 x 400).

use std::path::Path;

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{HSTRING, PCWSTR};

/// What the writer takes: `side` x `side` frames, mono 16-bit sound.
pub struct WriterOptions {
    pub side: u32,
    pub fps: u32,
    pub video_bitrate: u32,
    pub audio_rate: u32,
    /// AAC's bytes a second: Media Foundation's encoder takes 12000, 16000,
    /// 20000 or 24000.
    pub audio_bytes_per_second: u32,
}

/// An MP4 file being written; `finish` closes it.
pub struct Mp4Writer {
    writer: IMFSinkWriter,
    video: u32,
    audio: u32,
    side: u32,
    frame_hns: i64,
}

fn err(what: &str) -> impl Fn(windows::core::Error) -> String + '_ {
    move |e| format!("{what}: {}", e.message())
}

/// 100 ns units of `us` microseconds.
fn hns(us: i64) -> i64 {
    us * 10
}

impl Mp4Writer {
    pub fn create(path: &Path, o: &WriterOptions) -> Result<Mp4Writer, String> {
        crate::mf::startup();
        // SAFETY: Media Foundation calls with valid arguments; the objects
        // are reference counted by the bindings.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1).map_err(err("attributes"))?;
            let attributes = attributes.ok_or("no attributes")?;
            attributes
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                .map_err(err("hardware"))?;
            let url = HSTRING::from(path.as_os_str());
            let writer = MFCreateSinkWriterFromURL(PCWSTR(url.as_ptr()), None, &attributes)
                .map_err(err("sink writer"))?;

            let size = (u64::from(o.side) << 32) | u64::from(o.side);
            let rate = (u64::from(o.fps) << 32) | 1;
            let square = (1u64 << 32) | 1;
            let video_out = MFCreateMediaType().map_err(err("media type"))?;
            video_out
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(err("video"))?;
            video_out
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(err("h264"))?;
            video_out
                .SetUINT32(&MF_MT_AVG_BITRATE, o.video_bitrate)
                .map_err(err("bitrate"))?;
            video_out
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(err("interlace"))?;
            video_out
                .SetUINT64(&MF_MT_FRAME_SIZE, size)
                .map_err(err("size"))?;
            video_out
                .SetUINT64(&MF_MT_FRAME_RATE, rate)
                .map_err(err("rate"))?;
            video_out
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, square)
                .map_err(err("aspect"))?;
            let video = writer.AddStream(&video_out).map_err(err("video stream"))?;

            let video_in = MFCreateMediaType().map_err(err("media type"))?;
            video_in
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(err("video"))?;
            video_in
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(err("rgb32"))?;
            video_in
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(err("interlace"))?;
            video_in
                .SetUINT64(&MF_MT_FRAME_SIZE, size)
                .map_err(err("size"))?;
            video_in
                .SetUINT64(&MF_MT_FRAME_RATE, rate)
                .map_err(err("rate"))?;
            video_in
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, square)
                .map_err(err("aspect"))?;
            // Rows from the top.
            video_in
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, o.side * 4)
                .map_err(err("stride"))?;
            writer
                .SetInputMediaType(video, &video_in, None)
                .map_err(err("video input"))?;

            let audio_out = MFCreateMediaType().map_err(err("media type"))?;
            audio_out
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(err("audio"))?;
            audio_out
                .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)
                .map_err(err("aac"))?;
            audio_out
                .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
                .map_err(err("bits"))?;
            audio_out
                .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, o.audio_rate)
                .map_err(err("audio rate"))?;
            audio_out
                .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)
                .map_err(err("channels"))?;
            audio_out
                .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, o.audio_bytes_per_second)
                .map_err(err("audio bitrate"))?;
            let audio = writer.AddStream(&audio_out).map_err(err("audio stream"))?;

            let audio_in = MFCreateMediaType().map_err(err("media type"))?;
            audio_in
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(err("audio"))?;
            audio_in
                .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
                .map_err(err("pcm"))?;
            audio_in
                .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
                .map_err(err("bits"))?;
            audio_in
                .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, o.audio_rate)
                .map_err(err("audio rate"))?;
            audio_in
                .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)
                .map_err(err("channels"))?;
            audio_in
                .SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2)
                .map_err(err("block"))?;
            audio_in
                .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, o.audio_rate * 2)
                .map_err(err("bytes"))?;
            writer
                .SetInputMediaType(audio, &audio_in, None)
                .map_err(err("audio input"))?;

            writer.BeginWriting().map_err(err("begin"))?;
            Ok(Mp4Writer {
                writer,
                video,
                audio,
                side: o.side,
                frame_hns: 10_000_000 / i64::from(o.fps.max(1)),
            })
        }
    }

    fn write(
        &mut self,
        stream: u32,
        bytes: &[u8],
        time_hns: i64,
        duration_hns: i64,
    ) -> Result<(), String> {
        // SAFETY: the buffer is locked for the copy of exactly its length.
        unsafe {
            let buffer = MFCreateMemoryBuffer(bytes.len() as u32).map_err(err("buffer"))?;
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None).map_err(err("lock"))?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
            buffer.Unlock().map_err(err("unlock"))?;
            buffer
                .SetCurrentLength(bytes.len() as u32)
                .map_err(err("length"))?;
            let sample = MFCreateSample().map_err(err("sample"))?;
            sample.AddBuffer(&buffer).map_err(err("add"))?;
            sample.SetSampleTime(time_hns).map_err(err("time"))?;
            sample
                .SetSampleDuration(duration_hns)
                .map_err(err("duration"))?;
            self.writer
                .WriteSample(stream, &sample)
                .map_err(err("write"))
        }
    }

    /// A frame (BGRA rows from the top, `side` x `side`) at `time_us`.
    pub fn video(&mut self, bgra: &[u8], time_us: i64) -> Result<(), String> {
        if bgra.len() != (self.side * self.side * 4) as usize {
            return Err("frame size".into());
        }
        let duration = self.frame_hns;
        self.write(self.video, bgra, hns(time_us), duration)
    }

    /// Sound (`audio_rate` mono) starting at `time_us`.
    pub fn audio(&mut self, pcm: &[i16], time_us: i64, rate: u32) -> Result<(), String> {
        if pcm.is_empty() {
            return Ok(());
        }
        let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        let duration = pcm.len() as i64 * 10_000_000 / i64::from(rate.max(1));
        self.write(self.audio, &bytes, hns(time_us), duration)
    }

    /// Writes the rest and closes the file.
    pub fn finish(self) -> Result<(), String> {
        // SAFETY: a plain call on the writer.
        unsafe { self.writer.Finalize().map_err(err("finalize")) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two seconds of a moving square and a tone become an MP4 the reader
    /// opens again.
    #[test]
    fn writes_a_round_video() {
        let dir = std::env::temp_dir().join(format!("tdr-write-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("round.mp4");
        let side = 64u32;
        let options = WriterOptions {
            side,
            fps: 30,
            video_bitrate: 300_000,
            audio_rate: 48_000,
            audio_bytes_per_second: 12_000,
        };
        let mut writer = Mp4Writer::create(&path, &options).expect("writer");
        let chunk = 48_000 / 30;
        for n in 0..60i64 {
            let time = n * 1_000_000 / 30;
            let mut frame = vec![40u8; (side * side * 4) as usize];
            let x = (n as u32 * 2) % (side - 8);
            for y in 20..28 {
                for dx in 0..8 {
                    let i = ((y * side + x + dx) * 4) as usize;
                    frame[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
            writer.video(&frame, time).expect("video");
            let pcm: Vec<i16> = (0..chunk)
                .map(|k| {
                    let t = (n as f32 * chunk as f32 + k as f32) / 48_000.;
                    ((t * 440. * std::f32::consts::TAU).sin() * 8000.) as i16
                })
                .collect();
            writer.audio(&pcm, time, 48_000).expect("audio");
        }
        writer.finish().expect("finish");
        let bytes = std::fs::read(&path).expect("file");
        assert!(bytes.len() > 1000, "{} bytes", bytes.len());
        assert_eq!(&bytes[4..8], b"ftyp");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
