//! The chat's background: the day's wallpaper and the chats' own ones.

use super::*;

/// A chat's own background drawn for a size.
pub(super) struct ChatBackgroundImage {
    pub(super) peer: PeerKey,
    pub(super) size: (u32, u32),
    /// Drawn for the dark theme (pictures are dimmed there).
    pub(super) dark: bool,
    pub(super) image: Arc<RenderImage>,
}

/// How many chats keep their drawn background (a full-size image each).
pub(super) const CHAT_BACKGROUNDS_KEPT: usize = 3;

impl MainView {
    /// The chat background (under messages and the empty-chat placeholder): the night
    /// theme's solid color, or the day wallpaper (`day_background`).
    pub(super) fn with_chat_background(&self, d: gpui::Div, day: Option<AnyElement>) -> gpui::Div {
        match day {
            Some(day) => d.relative().overflow_hidden().child(day),
            None => d.bg(c(tdr_theme::NIGHT_CHAT_BACKGROUND)),
        }
    }

    /// The open chat's own background (`Data::WallPaper` set for the chat):
    /// drawn for the chat area (its width, the window's height under the
    /// title) and placed as tdesktop's `SectionWidget::PaintBackground`
    /// (a picture covering it from its center, a pattern tiled from its top
    /// and center). Kept per chat for the last few chats; while a new size
    /// is drawn the old picture is stretched.
    pub(super) fn chat_background(
        &mut self,
        top: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let peer = self.selected?;
        let wallpaper = self.chat_wallpapers.get(&peer)?.clone()?;
        let viewport = window.viewport_size();
        let width = self.chat_width(window).max(1.);
        let height = (f32::from(viewport.height) - TITLE_HEIGHT).max(1.);
        let scale = window.scale_factor();
        let size = (
            (width * scale).ceil().max(1.) as u32,
            (height * scale).ceil().max(1.) as u32,
        );
        let found = self
            .chat_wallpaper_images
            .iter()
            .position(|i| i.peer == peer);
        let dark = self.dark;
        let fresh = found.is_some_and(|ix| {
            let drawn = &self.chat_wallpaper_images[ix];
            drawn.size == size && drawn.dark == dark
        });
        if !fresh && !self.chat_wallpaper_busy {
            self.chat_wallpaper_busy = true;
            cx.spawn(async move |this, cx| {
                let image = cx
                    .background_executor()
                    .spawn(async move {
                        crate::wallpaper::render_chat(&wallpaper, dark, size.0, size.1)
                    })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.chat_wallpaper_busy = false;
                    let images = &mut view.chat_wallpaper_images;
                    if let Some(ix) = images.iter().position(|i| i.peer == peer) {
                        let old = images.remove(ix);
                        cx.drop_image(old.image, None);
                    }
                    images.push(ChatBackgroundImage {
                        peer,
                        size,
                        dark,
                        image: Arc::new(image),
                    });
                    while images.len() > CHAT_BACKGROUNDS_KEPT {
                        let old = images.remove(0);
                        cx.drop_image(old.image, None);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        let image = self.chat_wallpaper_images[found?].image.clone();
        Some(
            img(image)
                .absolute()
                .left_0()
                .top(px(-top))
                .w(px(width))
                .h(px(height))
                .object_fit(gpui::ObjectFit::Fill)
                .into_any_element(),
        )
    }

    /// The day wallpaper, shown in the chat area from `top` down. Our own difference
    /// from tdesktop, which draws it for the chat area's exact size and stretches the
    /// old one while it resizes: it is drawn once for the whole screen (the window's
    /// display) and pinned to the window's top left, so resizing the window or the
    /// chat list only shows more or less of it, never stretches or moves it.
    pub(super) fn day_background(
        &mut self,
        top: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.dark {
            return None;
        }
        let viewport = window.viewport_size();
        let screen = window
            .display(cx)
            .map(|d| d.bounds().size)
            .unwrap_or(viewport);
        let width = f32::from(screen.width).max(f32::from(viewport.width));
        let height = f32::from(screen.height).max(f32::from(viewport.height)) - TITLE_HEIGHT;
        let scale = window.scale_factor();
        let size = (
            (width * scale).ceil().max(1.) as u32,
            (height * scale).ceil().max(1.) as u32,
        );
        // Device pixels one to one.
        let (width, height) = (size.0 as f32 / scale, size.1 as f32 / scale);
        let left = self.filters_width()
            + if self.one_column() {
                0.
            } else {
                self.dialogs_width(window)
            };
        if self.day_background.as_ref().is_none_or(|(s, _)| *s != size) && !self.day_background_busy
        {
            self.day_background_busy = true;
            cx.spawn(async move |this, cx| {
                let image = cx
                    .background_executor()
                    .spawn(async move { crate::wallpaper::day_background(size.0, size.1) })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.day_background_busy = false;
                    if let Some((_, old)) = view.day_background.replace((size, Arc::new(image))) {
                        // Its texture would stay in the atlas otherwise.
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        let element = match &self.day_background {
            Some((_, image)) => img(image.clone())
                .absolute()
                .left(px(-left))
                .top(px(-top))
                .w(px(width))
                .h(px(height))
                .object_fit(gpui::ObjectFit::Fill)
                .into_any_element(),
            None => div()
                .absolute()
                .left(px(-left))
                .top(px(-top))
                .w(px(width))
                .h(px(height))
                .overflow_hidden()
                .child(crate::wallpaper::default_gradient())
                .into_any_element(),
        };
        Some(element)
    }

    /// The day wallpaper as last drawn, from its top left, one to one.
    pub(super) fn day_background_image(&self, window: &Window) -> Option<gpui::Img> {
        let (size, image) = self.day_background.as_ref()?;
        let scale = window.scale_factor();
        Some(
            img(image.clone())
                .absolute()
                .top_0()
                .left_0()
                .w(gpui::px(size.0 as f32 / scale))
                .h(gpui::px(size.1 as f32 / scale))
                .object_fit(gpui::ObjectFit::Fill),
        )
    }
}
