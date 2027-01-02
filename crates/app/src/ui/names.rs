//! Names with what stands beside them: badges, verification icons, statuses.

use super::*;

/// A chat's icon before its name and the icon's offset (`ChatTypeIcon`).
pub(super) fn chat_type_icon(item: &DialogItem) -> Option<(Icon, f32)> {
    match item.kind {
        _ if item.extra.community.is_some() => Some((Icon::ChatForum, 1.)),
        ChatKind::Group if item.rights.forum => Some((Icon::ChatForum, 1.)),
        ChatKind::Group => Some((Icon::ChatGroup, 1.)),
        ChatKind::Channel => Some((Icon::ChatChannel, 3.)),
        ChatKind::Bot => Some((Icon::ChatBot, 1.)),
        ChatKind::User => None,
    }
}

/// The colors of what stands by a name: the verified star and its check, the
/// Premium star, one-colored statuses and the verifications.
#[derive(Clone, Copy)]
pub(super) struct BadgeColors {
    pub(super) star: tdr_theme::Color,
    pub(super) check: tdr_theme::Color,
    pub(super) status: tdr_theme::Color,
}

/// The verification's icon in its square, `shift` to the side, and the width
/// it takes with `skip` after it (`CreateBotVerifiedEmoji`).
pub(super) fn verification_icon(
    id: i64,
    color: tdr_theme::Color,
    shift: f32,
    skip: f32,
) -> (gpui::Div, f32) {
    let outer = scale::device(VERIFICATION_SIZE);
    let inner = (outer * 0.88).round();
    let inset = ((outer - inner) / 2.).floor() / scale::get();
    let width = outer / scale::get() + lg(skip);
    let color: gpui::Hsla = c(color).into();
    let icon = div()
        .flex_none()
        .w(gpui::px(width))
        .h(gpui::px(outer / scale::get()))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let at = point(
                        bounds.origin.x + gpui::px(shift + inset),
                        bounds.origin.y + gpui::px(inset),
                    );
                    crate::custom_emoji::paint_still_colored(id, at, inner as u32, color, window);
                },
            )
            .size_full(),
        );
    (icon, width)
}

impl MainView {
    /// An organization's own verification before a name (`PeerBadge::
    /// drawVerified`): the still icon at `kBotVerifiedScale` in an
    /// `emojiSize` square moved 1 px to the left, and `skip` after it.
    /// Nothing with "Hide Third-Party Verification".
    pub(super) fn verification(
        &self,
        id: Option<i64>,
        active: bool,
        skip: f32,
    ) -> Option<(gpui::Div, f32)> {
        self.verification_in(id, self.badge_colors(active).star, skip)
    }

    pub(super) fn verification_in(
        &self,
        id: Option<i64>,
        color: tdr_theme::Color,
        skip: f32,
    ) -> Option<(gpui::Div, f32)> {
        let id = id.filter(|_| !crate::app_settings::hide_third_party_verification())?;
        Some(verification_icon(id, color, -lg(1.), skip))
    }

    /// The same before the author's name in a bubble, in the name's color.
    pub(super) fn author_verification(
        &self,
        item: &MessageItem,
        color: u8,
    ) -> Option<(gpui::Div, f32)> {
        let id = (item.author.verification)
            .filter(|_| !crate::app_settings::hide_third_party_verification())?;
        Some(verification_icon(
            id,
            name_color(self.palette(), color),
            0.,
            3.,
        ))
    }

    /// The star or the emoji status after an author's name in a bubble, in the
    /// name's color (`Message::paintFromName`).
    pub(super) fn render_name_status(
        &self,
        badge: crate::bridge::PeerBadge,
        color: Color,
        window: &Window,
    ) -> gpui::Div {
        let color = Color(color.rgba() & !0xff | 115);
        let w = icon_width(Icon::PremiumStar, window);
        let place = div().flex_none().w(gpui::px(w)).h_full();
        match badge {
            crate::bridge::PeerBadge::Status { id, .. } => {
                let side = crate::custom_emoji::size_normal();
                // `AdjustCustomEmojiSize`: larger than `emojiSize`.
                let skip = (lg(EMOJI_SIZE) - side as f32 / scale::get()) / 2.;
                place.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let at = point(
                                bounds.origin.x - gpui::px(2. * skip),
                                bounds.origin.y + gpui::px(skip),
                            );
                            crate::custom_emoji::paint(id, at, side, c(color).into(), window);
                        },
                    )
                    .size_full(),
                )
            }
            _ => place.child(icon(Icon::PremiumStar, color, window)),
        }
    }

    /// [`Self::name_with_badge`] with the verification before it.
    pub(super) fn name_with_verification(
        &self,
        (name, badge, verification): (&str, crate::bridge::PeerBadge, Option<i64>),
        active: bool,
        skip: f32,
        window: &Window,
    ) -> AnyElement {
        self.name_sized((name, badge, verification), FONT_SIZE, active, skip, window)
    }

    /// [`Self::name_with_verification`] in a font of another size.
    pub(super) fn name_sized(
        &self,
        (name, badge, verification): (&str, crate::bridge::PeerBadge, Option<i64>),
        size: f32,
        active: bool,
        skip: f32,
        window: &Window,
    ) -> AnyElement {
        self.name_line(
            (name, badge, verification),
            size,
            self.badge_colors(active),
            skip,
            false,
            window,
        )
    }

    /// The same, but a name that doesn't fit runs (`Ui::MarqueeLabel`), and the
    /// badges may have the colors of what is under them.
    pub(super) fn name_running(
        &self,
        name: (&str, crate::bridge::PeerBadge, Option<i64>),
        size: f32,
        colors: Option<BadgeColors>,
        skip: f32,
        window: &Window,
    ) -> AnyElement {
        let colors = colors.unwrap_or_else(|| self.badge_colors(false));
        self.name_line(name, size, colors, skip, true, window)
    }

    pub(super) fn badge_colors(&self, active: bool) -> BadgeColors {
        let p = self.palette();
        let (star, check) = if active {
            (
                p.dialogs_verified_icon_bg_active,
                p.dialogs_verified_icon_fg_active,
            )
        } else {
            (p.dialogs_verified_icon_bg, p.dialogs_verified_icon_fg)
        };
        BadgeColors {
            star,
            check,
            status: star,
        }
    }

    pub(super) fn name_line(
        &self,
        (name, badge, verification): (&str, crate::bridge::PeerBadge, Option<i64>),
        size: f32,
        colors: BadgeColors,
        skip: f32,
        running: bool,
        window: &Window,
    ) -> AnyElement {
        let name = self.badge_after(name, badge, size, colors, running, window);
        match self.verification_in(verification, colors.status, skip) {
            Some((icon, _)) => div()
                .w_full()
                .flex()
                .child(icon)
                .child(div().flex_1().min_w(gpui::px(0.)).child(name))
                .into_any_element(),
            None => name,
        }
    }

    /// A name cut to leave room for its badge, the badge right after it
    /// (`PeerBadge::drawGetWidth`: the icon at `min(nameWidth, width - iconWidth)`).
    pub(super) fn name_with_badge(
        &self,
        name: &str,
        badge: crate::bridge::PeerBadge,
        active: bool,
        window: &Window,
    ) -> AnyElement {
        self.badge_after(
            name,
            badge,
            FONT_SIZE,
            self.badge_colors(active),
            false,
            window,
        )
    }

    /// What stands after a name, without the name.
    pub(super) fn badge_alone(
        &self,
        badge: crate::bridge::PeerBadge,
        size: f32,
        window: &Window,
    ) -> AnyElement {
        self.badge_after("", badge, size, self.badge_colors(false), false, window)
    }

    pub(super) fn badge_after(
        &self,
        name: &str,
        badge: crate::bridge::PeerBadge,
        size: f32,
        colors: BadgeColors,
        running: bool,
        window: &Window,
    ) -> AnyElement {
        let line = |name: &str| {
            let line = one_line(name.to_string());
            if running { line.running() } else { line }
        };
        let (bg, fg) = (colors.star, colors.check);
        let icon_el = match badge {
            crate::bridge::PeerBadge::None => return line(name).into_any_element(),
            crate::bridge::PeerBadge::Verified => div()
                .relative()
                .child(icon(Icon::VerifiedStar, bg, window))
                .child(div().absolute().left_0().top_0().child(icon(
                    Icon::VerifiedCheck,
                    fg,
                    window,
                ))),
            crate::bridge::PeerBadge::Premium => {
                div().child(icon(Icon::PremiumStar, colors.status, window))
            }
            crate::bridge::PeerBadge::Status { id, verified } => {
                // The status's custom emoji in the star's place; text colored
                // ones take the star's color (`premiumFg`).
                let side = crate::custom_emoji::size_normal();
                let side_l = side as f32 / scale::get();
                let line_h = f32::from(scale::font(size).line_height());
                let color: gpui::Hsla = c(colors.status).into();
                let status = div()
                    .w(gpui::px(side_l + lg(4.)))
                    .h(gpui::px(line_h))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let at = point(
                                    bounds.origin.x + gpui::px(lg(2.)),
                                    bounds.origin.y + gpui::px(((line_h - side_l) / 2.).floor()),
                                );
                                crate::custom_emoji::paint(id, at, side, color, window);
                            },
                        )
                        .size_full(),
                    );
                let check = verified.then(|| {
                    div()
                        .relative()
                        .child(icon(Icon::VerifiedStar, bg, window))
                        .child(div().absolute().left_0().top_0().child(icon(
                            Icon::VerifiedCheck,
                            fg,
                            window,
                        )))
                });
                div().flex().children(check).child(status)
            }
        };
        let name_w = text_width_emoji(window, name, size, FontWeight::SEMIBOLD);
        div()
            .w_full()
            .flex()
            .items_start()
            .child(
                div()
                    .flex_shrink()
                    .min_w(gpui::px(0.))
                    .w(gpui::px(name_w.ceil() + 1.))
                    .child(one_line(name.to_string())),
            )
            .child(icon_el.flex_none())
            .into_any_element()
    }
}
