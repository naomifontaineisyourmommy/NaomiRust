//! AAC through the system's decoder: HE-AAC (most of internet radio and some
//! music) and surround sound of videos, which symphonia doesn't decode.

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::GUID;

/// 100 ns units, Media Foundation's time.
const UNITS: f64 = 1e7;

pub struct AacDecoder {
    transform: IMFTransform,
    rate: u32,
    channels: usize,
    /// The moment after the last frame given.
    end: f64,
}

// Media Foundation's transforms are free-threaded, and one thread uses it.
unsafe impl Send for AacDecoder {}

fn text(e: windows::core::Error) -> String {
    format!("aac: {e}")
}

impl AacDecoder {
    /// `config` is the track's AudioSpecificConfig.
    pub fn new(config: &[u8]) -> Result<AacDecoder, String> {
        let (rate, channels) = base_format(config).ok_or("aac: no config")?;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(text)?;
            let transform: IMFTransform =
                CoCreateInstance(&CLSID_MSAACDecMFT, None, CLSCTX_INPROC_SERVER).map_err(text)?;
            // The end of HEAACWAVEINFO (raw packets, no profile told), then the config.
            let mut user = vec![0u8; 12];
            user[2] = 0xfe;
            user.extend_from_slice(config);
            let input = MFCreateMediaType().map_err(text)?;
            input
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .and_then(|()| input.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC))
                .and_then(|()| input.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0))
                .and_then(|()| input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate))
                .and_then(|()| input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels))
                .and_then(|()| input.SetBlob(&MF_MT_USER_DATA, &user))
                .and_then(|()| transform.SetInputType(0, &input, 0))
                .map_err(text)?;
            let mut decoder = AacDecoder {
                transform,
                rate,
                channels: channels as usize,
                end: 0.,
            };
            decoder.choose_output()?;
            Ok(decoder)
        }
    }

    /// Takes the first float format offered (the rate of HE-AAC is twice the
    /// packets' one).
    fn choose_output(&mut self) -> Result<(), String> {
        unsafe {
            for i in 0.. {
                let t = self.transform.GetOutputAvailableType(0, i).map_err(text)?;
                let kind: GUID = t.GetGUID(&MF_MT_SUBTYPE).map_err(text)?;
                if kind != MFAudioFormat_Float {
                    continue;
                }
                self.transform.SetOutputType(0, &t, 0).map_err(text)?;
                self.rate = t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).map_err(text)?;
                self.channels = t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).map_err(text)? as usize;
                break;
            }
        }
        Ok(())
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn reset(&mut self) {
        let _ = unsafe { self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0) };
    }

    /// Decodes a packet of the moment `at` into `out` (interleaved, maybe
    /// nothing yet); the moment of the first frame given.
    pub fn decode(&mut self, packet: &[u8], at: f64, out: &mut Vec<f32>) -> Result<f64, String> {
        out.clear();
        unsafe {
            let sample = MFCreateSample().map_err(text)?;
            let buffer = MFCreateMemoryBuffer(packet.len() as u32).map_err(text)?;
            let mut to = std::ptr::null_mut();
            buffer.Lock(&mut to, None, None).map_err(text)?;
            std::ptr::copy_nonoverlapping(packet.as_ptr(), to, packet.len());
            buffer
                .Unlock()
                .and_then(|()| buffer.SetCurrentLength(packet.len() as u32))
                .and_then(|()| sample.AddBuffer(&buffer))
                .and_then(|()| sample.SetSampleTime((at * UNITS).round() as i64))
                .map_err(text)?;
            if self.transform.ProcessInput(0, &sample, 0).is_err() {
                // A damaged packet.
                return Ok(at);
            }
        }
        let mut start = None;
        while let Some(moment) = self.output(out)? {
            start.get_or_insert(moment);
        }
        Ok(start.unwrap_or(at))
    }

    /// Appends one decoded buffer, `None` when it wants the next packet.
    fn output(&mut self, out: &mut Vec<f32>) -> Result<Option<f64>, String> {
        unsafe {
            let info = self.transform.GetOutputStreamInfo(0).map_err(text)?;
            let sample = MFCreateSample().map_err(text)?;
            let buffer = MFCreateMemoryBuffer(info.cbSize.max(1 << 16)).map_err(text)?;
            sample.AddBuffer(&buffer).map_err(text)?;
            let mut data = [MFT_OUTPUT_DATA_BUFFER {
                pSample: std::mem::ManuallyDrop::new(Some(sample.clone())),
                ..Default::default()
            }];
            let mut status = 0;
            let result = self.transform.ProcessOutput(0, &mut data, &mut status);
            let [data] = data;
            drop(std::mem::ManuallyDrop::into_inner(data.pSample));
            drop(std::mem::ManuallyDrop::into_inner(data.pEvents));
            match result {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    let before = (self.rate, self.channels);
                    self.choose_output()?;
                    if (self.rate, self.channels) != before {
                        return Err("aac: the format changed".into());
                    }
                    return self.output(out);
                }
                Err(e) => return Err(text(e)),
            }
            let buffer = sample.ConvertToContiguousBuffer().map_err(text)?;
            let (mut from, mut length) = (std::ptr::null_mut(), 0);
            buffer
                .Lock(&mut from, None, Some(&mut length))
                .map_err(text)?;
            let count = length as usize / size_of::<f32>();
            out.extend_from_slice(std::slice::from_raw_parts(from.cast::<f32>(), count));
            buffer.Unlock().map_err(text)?;
            let moment = sample
                .GetSampleTime()
                .map_or(self.end, |t| t as f64 / UNITS);
            let frames = count / self.channels.max(1);
            self.end = moment + frames as f64 / f64::from(self.rate.max(1));
            Ok(Some(moment))
        }
    }
}

/// The packets' own rate and channels of an AudioSpecificConfig.
fn base_format(config: &[u8]) -> Option<(u32, u32)> {
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let mut bits = config
        .iter()
        .flat_map(|b| (0..8).rev().map(move |i| u32::from(b >> i & 1)));
    let mut take = |n: usize| (0..n).try_fold(0, |v, _| Some(v << 1 | bits.next()?));
    if take(5)? == 31 {
        take(6)?;
    }
    let rate = match take(4)? {
        15 => take(24)?,
        i => *RATES.get(i as usize)?,
    };
    let channels = match take(4)? {
        n @ 1..=6 => n,
        7 => 8,
        _ => return None,
    };
    Some((rate, channels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configs() {
        // AAC-LC 44.1 kHz stereo; HE-AAC of 24 kHz packets in mono; 5.1.
        assert_eq!(base_format(&[0x12, 0x10]), Some((44_100, 2)));
        assert_eq!(base_format(&[0x2b, 0x09, 0x88, 0x00]), Some((24_000, 1)));
        assert_eq!(base_format(&[0x11, 0xb0]), Some((48_000, 6)));
        assert_eq!(base_format(&[0x12]), None);
    }

    /// The system opens both kinds symphonia refuses.
    #[test]
    fn opens_what_symphonia_does_not() {
        let he = AacDecoder::new(&[0x2b, 0x09, 0x88, 0x00]).unwrap();
        assert_eq!(he.rate(), 48_000);
        let surround = AacDecoder::new(&[0x11, 0xb0]).unwrap();
        assert_eq!((surround.rate(), surround.channels()), (48_000, 6));
    }
}
