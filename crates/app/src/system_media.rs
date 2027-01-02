//! The system's player (`base::Platform::SystemMediaControls`): what plays is shown in
//! Windows' media overlay, its buttons and the keyboard's media keys come back. Elsewhere
//! nothing of it.

/// A button of the overlay or a media key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Pressed {
    Play,
    Pause,
    Stop,
    Next,
    Previous,
}

/// What the overlay shows.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub paused: bool,
    pub next: bool,
    pub previous: bool,
    /// The song's picture and what tells it from others.
    pub cover: Option<Cover>,
}

#[derive(Clone)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Cover {
    pub key: i64,
    pub image: std::sync::Arc<gpui::RenderImage>,
}

impl PartialEq for Cover {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl std::fmt::Debug for Cover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cover({})", self.key)
    }
}

pub use platform::Controls;

#[cfg(windows)]
mod platform {
    use std::sync::mpsc;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
        SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs as PressedArgs,
    };
    use windows::Storage::Streams::{
        DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::{
        ISystemMediaTransportControlsInterop, RO_INIT_MULTITHREADED, RoInitialize,
    };
    use windows::core::{HSTRING, Result};

    use super::{Cover, Playing, Pressed};

    /// The overlay is told of changes in a thread of its own: it may take long.
    pub struct Controls {
        shown: Option<Playing>,
        changes: mpsc::Sender<Option<Playing>>,
    }

    impl Controls {
        pub fn new(
            window: &gpui::Window,
            pressed: impl Fn(Pressed) + Send + Sync + 'static,
        ) -> Option<Self> {
            let handle = HasWindowHandle::window_handle(window).ok()?;
            let RawWindowHandle::Win32(handle) = handle.as_raw() else {
                return None;
            };
            let made = controls(HWND(handle.hwnd.get() as *mut _), pressed);
            let controls = made
                .inspect_err(|e| tracing::warn!("the system's player: {e}"))
                .ok()?;
            let (changes, changed) = mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("system player".into())
                .spawn(move || tell(&controls, &changed));
            spawned.ok()?;
            Some(Self {
                shown: None,
                changes,
            })
        }

        /// `None`: nothing plays.
        pub fn show(&mut self, playing: Option<Playing>) {
            if self.shown != playing {
                self.shown.clone_from(&playing);
                let _ = self.changes.send(playing);
            }
        }
    }

    fn controls(
        window: HWND,
        pressed: impl Fn(Pressed) + Send + Sync + 'static,
    ) -> Result<SystemMediaTransportControls> {
        let interop = windows::core::factory::<
            SystemMediaTransportControls,
            ISystemMediaTransportControlsInterop,
        >()?;
        // SAFETY: the window is this program's own and is there.
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(window)? };
        controls.SetIsEnabled(false)?;
        controls.ButtonPressed(&TypedEventHandler::new(
            move |_, args: windows::core::Ref<'_, PressedArgs>| {
                let button = args.ok()?.Button()?;
                let what = match button {
                    Button::Play => Pressed::Play,
                    Button::Pause => Pressed::Pause,
                    Button::Stop => Pressed::Stop,
                    Button::Next => Pressed::Next,
                    Button::Previous => Pressed::Previous,
                    _ => return Ok(()),
                };
                pressed(what);
                Ok(())
            },
        ))?;
        Ok(controls)
    }

    fn tell(controls: &SystemMediaTransportControls, changed: &mpsc::Receiver<Option<Playing>>) {
        // SAFETY: this thread's own, before it uses anything of WinRT.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        let mut told: Option<Playing> = None;
        while let Ok(mut playing) = changed.recv() {
            // Only the last of those that came meanwhile.
            while let Ok(newer) = changed.try_recv() {
                playing = newer;
            }
            if let Err(e) = update(controls, playing.as_ref(), told.as_ref()) {
                tracing::debug!("the system's player: {e}");
            }
            told = playing;
        }
        let _ = controls.SetIsEnabled(false);
    }

    fn update(
        controls: &SystemMediaTransportControls,
        playing: Option<&Playing>,
        told: Option<&Playing>,
    ) -> Result<()> {
        let display = controls.DisplayUpdater()?;
        let Some(playing) = playing else {
            controls.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
            display.ClearAll()?;
            display.Update()?;
            return controls.SetIsEnabled(false);
        };
        controls.SetIsEnabled(true)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsStopEnabled(true)?;
        controls.SetIsNextEnabled(playing.next)?;
        controls.SetIsPreviousEnabled(playing.previous)?;
        controls.SetPlaybackStatus(if playing.paused {
            MediaPlaybackStatus::Paused
        } else {
            MediaPlaybackStatus::Playing
        })?;
        let same = told.is_some_and(|told| {
            (&told.title, &told.artist, &told.cover)
                == (&playing.title, &playing.artist, &playing.cover)
        });
        if same {
            return Ok(());
        }
        display.ClearAll()?;
        display.SetType(MediaPlaybackType::Music)?;
        let music = display.MusicProperties()?;
        music.SetTitle(&HSTRING::from(&playing.title))?;
        music.SetArtist(&HSTRING::from(&playing.artist))?;
        // The names first: a picture may take long.
        display.Update()?;
        if let Some(cover) = &playing.cover
            && let Some(png) = png(cover)
        {
            display.SetThumbnail(&picture(&png)?)?;
            display.Update()?;
        }
        Ok(())
    }

    fn picture(png: &[u8]) -> Result<RandomAccessStreamReference> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(png)?;
        writer.StoreAsync()?.get()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        RandomAccessStreamReference::CreateFromStream(&stream)
    }

    /// GPUI's pictures are BGRA.
    fn png(cover: &Cover) -> Option<Vec<u8>> {
        let size = cover.image.size(0);
        let mut bytes = cover.image.as_bytes(0)?.to_vec();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let (w, h) = (size.width.0 as u32, size.height.0 as u32);
        let image = image::RgbaImage::from_raw(w, h, bytes)?;
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).ok()?;
        Some(png.into_inner())
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{Playing, Pressed};

    pub struct Controls;

    impl Controls {
        pub fn new(_: &gpui::Window, _: impl Fn(Pressed) + Send + Sync + 'static) -> Option<Self> {
            None
        }

        pub fn show(&mut self, _: Option<Playing>) {}
    }
}
