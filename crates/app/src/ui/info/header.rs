//! The profile's header (`Info::Profile::TopBar`): the photo, the name and the
//! status that go into the bar as the page is scrolled, the buttons under them.

use crate::ui::{ChatAct, ProfileAct};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Rgba, StatefulInteractiveElement, Styled, Window, canvas, div, point, prelude::FluentBuilder,
};
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::gifts::PostsOf;
use tdr_data::tdr_storage::{PeerKey, PeerKind};
use tdr_theme::Color;

use super::{COVER_ACTIONS, Entry, InfoPage, LAYER_BAR, MediaKind, Place};
use crate::anim::mix;
use crate::bridge::profile::{ProfileKey, ProfileView};
use crate::bridge::{Command, Compose, DialogItem};
use crate::icons::{self, Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry as MenuEntry, MenuAction, PopupMenu};
use crate::present::{self, count_text};
use crate::scale::{self, lg, px};
use crate::ui::layers::{BOX_RADIUS, LayerBox};
use crate::ui::settings::CoverLabel;
use crate::ui::{BadgeColors, MainView, c, text_width_emoji};

/// `infoProfileTopBarPhotoSize`, `...PhotoTop`, `...TitleTop`, `...StatusTop`.
const PHOTO: f32 = 80.;
const PHOTO_TOP: f32 = 24.;
pub(super) const TITLE_TOP: f32 = 113.;
const STATUS_TOP: f32 = 134.;
/// `titleWithSubtitlePosition`, `subtitlePosition`.
const TITLE_MIN: (f32, f32) = (16., 9.);
const STATUS_MIN: (f32, f32) = (16., 30.);
const TITLE_FONT: f32 = 14.;
const STATUS_FONT: f32 = 13.;
/// `infoTopicCover.photo`, `infoForumTopicIcon`: a topic's icon.
const TOPIC_EMOJI: f32 = 36.;
const TOPIC_ICON: f32 = 32.;
/// `infoProfileTopBarTopicStatusButton`: the button with the topic's group.
const GROUP_FONT: f32 = 12.;
const GROUP_HEIGHT: f32 = 18.;
const GROUP_RADIUS: f32 = 4.;
const GROUP_PADDING: f32 = 12.;
const GROUP_ARROW: f32 = 2.;
/// `infoLayerTopBarBack`, `infoLayerTopBarClose`.
const BACK_WIDTH: f32 = 60.;
const CLOSE_WIDTH: f32 = 48.;
/// `infoProfileTopBarActionButton*`.
const ACTION: f32 = 52.;
const ACTION_SPACE: f32 = 10.;
const ACTION_PADDING: f32 = 18.;
const ACTION_BOTTOM: f32 = 16.;
const ACTION_ICON: f32 = 23.;
const ACTION_ICON_TOP: f32 = 6.;
const ACTION_TEXT_TOP: f32 = 30.;
const ACTION_FONT: f32 = 11.;
const ACTION_BG_OPACITY: f32 = 0.16;
/// `kIconFadeStart`.
const ICON_FADE: f32 = 0.4;
/// `infoProfileTopBarPhotoBgShift`, `...NoActionsShift`.
const GLOW_SHIFT: f32 = 55.;
const GLOW_SHIFT_NO_ACTIONS: f32 = 30.;
/// `emojiSize`, `kMinPatternRadius`.
const PATTERN: f32 = 18.;
const PATTERN_MIN: f32 = 1.5;

const WHITE: Color = Color(0xff_ff_ff_ff);
const BLACK: Color = Color(0x00_00_00_ff);

/// A button under the name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum CoverAct {
    Message,
    Join,
    Mute,
    Unmute,
    Call,
    Discuss,
    Manage,
    LiveStream,
    VideoChat,
    Gift,
    Report,
    Leave,
    More,
    /// Our own profile's.
    SetPhoto,
    AddStory,
    EditInfo,
}

impl CoverAct {
    fn look(self) -> (&'static str, Icon) {
        match self {
            CoverAct::Message => ("Message", Icon::ProfileMessage),
            CoverAct::Join => ("Join", Icon::ProfileJoin),
            CoverAct::Mute => ("Mute", Icon::ProfileMute),
            CoverAct::Unmute => ("Unmute", Icon::ProfileUnmute),
            CoverAct::Call => ("Call", Icon::ProfileCall),
            CoverAct::Discuss => ("Discuss", Icon::ProfileMessage),
            CoverAct::Manage => ("Manage", Icon::ProfileManage),
            CoverAct::LiveStream => ("Live stream", Icon::ProfileLiveStream),
            CoverAct::VideoChat => ("Video chat", Icon::ProfileLiveStream),
            CoverAct::Gift => ("Gift", Icon::ProfileGift),
            CoverAct::Report => ("Report", Icon::ProfileReport),
            CoverAct::Leave => ("Leave", Icon::ProfileLeave),
            CoverAct::More => ("More", Icon::ProfileMore),
            CoverAct::SetPhoto => ("Set Photo", Icon::ProfileSetPhoto),
            CoverAct::AddStory => ("Add Story", Icon::ProfileAddStory),
            CoverAct::EditInfo => ("Edit Info", Icon::ProfileEditInfo),
        }
    }
}

/// What the buttons depend on (`TopBar::setupActions`).
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct ActsOf {
    pub side: bool,
    pub me: bool,
    pub user: bool,
    pub muted: bool,
    pub calls: bool,
    pub channel: bool,
    /// A group or channel we are not in.
    pub out: bool,
    pub discussion: bool,
    pub admin: bool,
    pub group_call: bool,
    pub gifts: bool,
    pub topic: bool,
}

pub(super) fn cover_acts(of: ActsOf) -> Vec<CoverAct> {
    const MOST: usize = 3;
    let mut list = Vec::new();
    if of.user {
        list.push(CoverAct::Message);
    }
    if of.out && !of.topic {
        list.push(CoverAct::Join);
    }
    if !of.me {
        list.push(if of.muted {
            CoverAct::Unmute
        } else {
            CoverAct::Mute
        });
    }
    let group = !of.user;
    let rest = [
        (!of.side && of.calls, CoverAct::Call),
        (of.discussion && !of.topic, CoverAct::Discuss),
        (group && of.admin && !of.out, CoverAct::Manage),
        (
            group && of.group_call,
            if of.channel {
                CoverAct::LiveStream
            } else {
                CoverAct::VideoChat
            },
        ),
        (of.gifts && !of.topic, CoverAct::Gift),
        (group && of.out && !of.admin && !of.topic, CoverAct::Report),
        (group && !of.out && !of.topic, CoverAct::Leave),
    ];
    for (shown, act) in rest {
        if list.len() < MOST && shown {
            list.push(act);
        }
    }
    if !of.side {
        list.push(CoverAct::More);
    }
    list
}

/// `CountContrast` with a background: which text is read on it.
fn luminance(v: Rgba) -> f32 {
    let channel = |x: f32| {
        if x <= 0.03928 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(v.r) + 0.7152 * channel(v.g) + 0.0722 * channel(v.b)
}

/// `CountContrast`.
pub(super) fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// `kMinContrast`: less than this between a color and the header's edge is not
/// read (`TopBar::adjustColors`).
const LEGIBLE: f32 = 5.5;

fn opaque(v: Rgba) -> Color {
    Color(u32::from(v) | 0xff)
}

/// How the header is painted: over the profile's color, or plainly.
struct Look {
    /// The middle and the edge.
    glow: Option<(Rgba, Rgba)>,
    name: Color,
    status: Color,
    online: Color,
    buttons: Color,
    button_bg: Rgba,
    button_over: Rgba,
    /// The badges after the name and before the status over a colored edge.
    badges: Option<BadgeColors>,
    /// The level's text and shape.
    level: (Color, Color),
    pattern: gpui::Hsla,
}

/// A piece of the pattern: its middle, its size, when it goes into the photo.
type Point = (f32, f32, f32, f32, f32);

/// `GenerateAnimatedPattern` around the photo.
fn pattern_points(ax: f32, ay: f32, aw: f32) -> Vec<Point> {
    let k = 0.8;
    let ah = aw;
    let (acx, acy) = (ax + aw / 2., ay + ah / 2.);
    let r48 = (48. * k + aw / 2.) * 120f32.to_radians().cos();
    let r16 = (16. * k + ah / 2.) * 160f32.to_radians().cos();
    let p = |v: f32| v * k;
    vec![
        (acx, ay - p(24.), 20., 0.02, 0.42),
        (acx, ay + ah + p(24.), 20., 0., 0.32),
        (ax - p(16.), acy - ah / 4. - p(8.), 23., 0., 0.4),
        (ax + aw + p(16.), acy - ah / 4. - p(8.), 18., 0., 0.4),
        (ax - p(16.), acy + ah / 4. + p(8.), 24., 0., 0.4),
        (ax + aw + p(12.), acy + ah / 4. + p(8.), 24., 0., 0.4),
        (ax - p(48.), acy, 19., 0.14, 0.6),
        (ax + aw + p(48.), acy, 19., 0.16, 0.64),
        (acx + r48, ay - p(36.), 17., 0.14, 0.7),
        (acx - r48, ay - p(36.), 17., 0.14, 0.9),
        (acx + r48, ay + ah + p(36.), 20., 0.2, 0.75),
        (acx - r48, ay + ah + p(36.), 20., 0.2, 0.85),
        (ax - p(56.), acy + r16, 20., 0.09, 0.45),
        (ax - p(56.), acy - r16, 21., 0.09, 0.45),
        (ax + aw + p(56.), acy + r16, 19., 0.09, 0.45),
        (ax + aw + p(56.), acy - r16, 18., 0.11, 0.45),
        (ax - p(96.), acy, 19., 0.14, 0.75),
        (ax + aw + p(96.), acy, 19., 0.2, 0.8),
    ]
}

/// Where the actions' buttons are: their top in the header and their height
/// (`TopBar::finalizeActions`).
fn actions_place(height: f32) -> (f32, f32) {
    let ratio = height / (lg(COVER_ACTIONS) + lg(LAYER_BAR));
    let full = lg(ACTION);
    let h = if ratio >= 1. {
        full
    } else if ratio <= 0.5 {
        0.
    } else {
        (full * (ratio - 0.5) / 0.5).floor()
    };
    (height - lg(ACTION_BOTTOM) - h, h)
}

fn mute_lottie(muted: bool) -> Option<&'static tdr_lottie::Animation> {
    use std::sync::LazyLock;
    type Animated = LazyLock<Option<tdr_lottie::Animation>>;
    static MUTING: Animated = LazyLock::new(|| {
        tdr_lottie::Animation::from_tgs(include_bytes!(
            "../../../../../assets/tdesktop-animations/profile_muting.tgs"
        ))
        .ok()
    });
    static UNMUTING: Animated = LazyLock::new(|| {
        tdr_lottie::Animation::from_tgs(include_bytes!(
            "../../../../../assets/tdesktop-animations/profile_unmuting.tgs"
        ))
        .ok()
    });
    if muted {
        MUTING.as_ref()
    } else {
        UNMUTING.as_ref()
    }
}

/// The bell while it is turned on or off, in one color.
fn mute_animation(muted: bool, since: std::time::Instant, color: Color) -> AnyElement {
    let side = lg(ACTION_ICON);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let Some(animation) = mute_lottie(muted) else {
                return;
            };
            let k = scale::get();
            let device = (side * k).round().max(1.) as u32;
            let frame = (since.elapsed().as_secs_f32() * animation.frame_rate) as usize;
            let frame = frame.min(animation.frame_count().saturating_sub(1));
            if let Some(mut pixmap) = animation.render(frame, device, device) {
                crate::vector::tint(&mut pixmap, color);
                let at = (
                    (f32::from(bounds.origin.x) * k).round(),
                    (f32::from(bounds.origin.y) * k).round(),
                );
                crate::vector::paint_animated("profile-mute", at, &pixmap, window);
            }
            crate::repaint::after_ms(16);
        },
    )
    .size(gpui::px(side))
    .into_any_element()
}

impl MainView {
    /// The chat of a profile: as the profile has it, else as the window knows it.
    pub(super) fn info_item(&self, key: ProfileKey) -> Option<DialogItem> {
        let known = self.chat_item(key.peer);
        match self.info.views.get(&key) {
            Some(view) => {
                let mut item = view.item.clone();
                // Muted in the list a moment ago.
                if let Some(known) = known.filter(|k| !k.is_saved) {
                    item.muted = known.muted;
                }
                Some(item)
            }
            None => known.cloned(),
        }
    }

    pub(super) fn info_acts(&self, place: Place, key: ProfileKey) -> Vec<CoverAct> {
        let Some(item) = self.info_item(key) else {
            return Vec::new();
        };
        let view = self.info.views.get(&key);
        let user = matches!(item.kind, ChatKind::User | ChatKind::Bot);
        let me = view.is_some_and(|v| v.me);
        let bot = item.kind == ChatKind::Bot;
        let deleted = view.is_some_and(|v| v.deleted);
        let gifts = match item.compose {
            Compose::Join { gift, .. } | Compose::MuteUnmute { gift, .. } => gift,
            _ => user && !me && !bot && !deleted,
        };
        let muted = match view.and_then(|v| v.topic.as_ref()) {
            Some(topic) => topic.muted,
            None => item.muted,
        };
        cover_acts(ActsOf {
            side: place == Place::Side,
            me,
            user,
            muted,
            calls: user && !bot && view.is_some_and(|v| v.info.can_call),
            channel: item.kind == ChatKind::Channel,
            out: item.rights.left,
            discussion: view.is_some_and(|v| v.linked.is_some()) && item.kind == ChatKind::Channel,
            admin: item.rights.creator || item.rights.admin,
            group_call: item.rights.group_call,
            gifts,
            topic: key.topic.is_some(),
        })
    }

    pub(super) fn has_actions(&self, place: Place, key: ProfileKey) -> bool {
        !self.info_acts(place, key).is_empty()
    }

    /// `StatusLabel`: under the name, and whether it is a link to the members.
    pub(super) fn info_status(&self, key: ProfileKey, item: &DialogItem) -> (String, bool) {
        let view = self.info.views.get(&key);
        if let Some(lastseen) = item.lastseen {
            return (
                present::lastseen_text(lastseen, chrono::Local::now()),
                false,
            );
        }
        let channel = item.kind == ChatKind::Channel;
        if !channel && item.kind != ChatKind::Group {
            return (item.status.clone(), false);
        }
        let people = self
            .info
            .people
            .get(&(key.peer, tdr_data::profile::MembersOf::Recent));
        let total = (view.and_then(|v| v.info.members))
            .or_else(|| people.map(|p| p.total))
            .unwrap_or(0);
        if total <= 0 {
            let text = match (channel, item.rights.public) {
                (true, true) => "public channel",
                (true, false) => "private channel",
                (false, true) => "public group",
                (false, false) => "private group",
            };
            return (text.into(), false);
        }
        if channel {
            return (count_text(total, "subscriber", "subscribers"), false);
        }
        let online = people
            .and_then(|p| crate::bridge::profile::online_text(total, &p.list, self.me_peer()));
        (
            online.unwrap_or_else(|| count_text(total, "member", "members")),
            key.peer.kind == PeerKind::Channel,
        )
    }

    fn info_look(&self, view: Option<&ProfileView>) -> Look {
        let p = self.palette();
        let set = view.and_then(|v| v.color.as_ref()).map(|color| {
            if self.dark && !color.dark.is_empty() {
                &color.dark
            } else {
                &color.light
            }
        });
        let rgba = |v: u32| gpui::rgba((v << 8) | 0xff);
        let faded = |color: Rgba, a: f32| Rgba {
            a: color.a * a,
            ..color
        };
        let blend = |a: Rgba, b: Rgba, t: f32| Rgba {
            r: mix(a.r, b.r, t),
            g: mix(a.g, b.g, t),
            b: mix(a.b, b.b, t),
            a: 1.,
        };
        let worn = view.and_then(|v| v.info.collectible.as_ref());
        let glow = match (worn, set.filter(|s| !s.is_empty())) {
            // A collectible status brings its own backdrop.
            (Some(w), _) => Some((rgba(w.center), rgba(w.edge))),
            (None, Some(set)) => Some((rgba(*set.get(1).unwrap_or(&set[0])), rgba(set[0]))),
            (None, None) => None,
        };
        let grey = if self.dark { 0.5 } else { 0.3 };
        let Some((center, edge)) = glow else {
            return Look {
                glow: None,
                name: p.window_bold_fg,
                status: p.window_sub_text_fg,
                online: p.window_active_text_fg,
                buttons: p.window_bold_fg,
                button_bg: faded(c(p.box_bg), 1. - ACTION_BG_OPACITY),
                button_over: faded(c(p.window_bg_over), 0.6),
                badges: None,
                level: (p.window_fg_active, p.window_bg_active),
                pattern: gpui::hsla(0., 0., grey, 0.6),
            };
        };
        let light = contrast(edge, c(WHITE)) < 1.6;
        let legible = |color: Color| contrast(c(color), edge) >= LEGIBLE;
        let over = |own: Color, strong: Color| match worn {
            _ if legible(own) => own,
            Some(w) => opaque(rgba(w.text)),
            None if light => BLACK,
            None => strong,
        };
        let name = over(p.window_bold_fg, p.group_call_members_fg);
        let status = over(p.window_sub_text_fg, p.group_call_video_sub_text_fg);
        let buttons = if light {
            BLACK
        } else {
            p.group_call_members_fg
        };
        let badges = (!legible(p.profile_verified_check_bg)).then(|| {
            let check = match (worn, set) {
                (Some(_), _) | (None, None) => blend(edge, center, 0.2),
                (None, Some(set)) => {
                    let last = rgba(*set.last().unwrap_or(&0));
                    let to = if set.len() == 1 { WHITE } else { BLACK };
                    blend(last, c(to), 0.2)
                }
            };
            BadgeColors {
                star: if light {
                    BLACK
                } else {
                    p.group_call_members_fg
                },
                check: opaque(check),
                status: if light {
                    BLACK
                } else {
                    p.group_call_video_sub_text_fg
                },
            }
        });
        let level = if legible(p.window_bg_active) {
            (p.window_fg_active, p.window_bg_active)
        } else {
            (opaque(edge), if light { BLACK } else { p.window_fg_active })
        };
        let pattern = match worn {
            // `CalculatePatternColors`.
            Some(w) => {
                let own = rgba(w.pattern_color);
                let deep = blend(own, c(BLACK), if self.dark { 140. } else { 160. } / 255.);
                if contrast(deep, edge) > contrast(own, edge) {
                    gpui::Hsla::from(deep)
                } else {
                    gpui::Hsla::from(own)
                }
            }
            None => gpui::hsla(0., 0., 0., 0.8),
        };
        Look {
            glow,
            name,
            status,
            online: name,
            buttons,
            button_bg: blend(edge, c(BLACK), ACTION_BG_OPACITY),
            button_over: faded(c(buttons), 0.125),
            badges,
            level,
            pattern,
        }
    }

    /// What is over a page's content.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn info_header(
        &self,
        place: Place,
        section: bool,
        entry: &Entry,
        (width, height): (f32, f32),
        heights: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bar = match &entry.page {
            InfoPage::Profile(key) => {
                let acts = self.info_acts(place, *key);
                let of = (*key, acts);
                return self.info_cover(place, section, of, (width, height), heights, window, cx);
            }
            InfoPage::Mine(key) => {
                // `TopBar::setupMyProfileActions`.
                let acts = vec![CoverAct::SetPhoto, CoverAct::AddStory, CoverAct::EditInfo];
                let of = (*key, acts);
                return self.info_cover(place, section, of, (width, height), heights, window, cx);
            }
            InfoPage::Saved(key) | InfoPage::Media(key, MediaKind::Saved) => {
                let text = present::count_text;
                let (found, count) = if matches!(entry.page, InfoPage::Saved(_)) {
                    let count = match &self.info.sublists {
                        Some(list) => text(list.len() as i32, "chat", "chats"),
                        None => "Loading...".into(),
                    };
                    (Some("Saved Messages".into()), count)
                } else {
                    let count = self.info.views.get(key).map_or(0, |v| v.counts.saved);
                    (
                        self.chat_item(key.peer).map(|c| c.name.clone()),
                        text(count, "saved message", "saved messages"),
                    )
                };
                let titled = entry.search.is_none() || entry.search_row;
                let layer = place == Place::Layer && !section;
                let (bar, name_font) = if layer {
                    (LAYER_BAR, scale::font(14.))
                } else {
                    (super::SECTION_BAR, scale::font(13.))
                };
                let small = scale::font(13.);
                let back = section || self.info_goes_back(place);
                let left = match (back, layer) {
                    (false, _) => 24.,
                    (true, true) => 60.,
                    (true, false) => 54.,
                };
                let p = self.palette();
                let lines = div()
                    .absolute()
                    .left(px(left))
                    .right(px(100.))
                    .top_0()
                    .h(px(bar))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        div()
                            .text_size(name_font.size)
                            .line_height(name_font.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.box_title_fg))
                            .child(one_line(found.unwrap_or_default())),
                    )
                    .child(
                        div()
                            .text_size(small.size)
                            .line_height(small.line_height())
                            .text_color(c(p.window_sub_text_fg))
                            .child(one_line(count)),
                    );
                self.plain_bar(place, section, entry, String::new(), window, cx)
                    .children(titled.then_some(lines))
            }
            InfoPage::Media(_, kind) => {
                let bar = if section || place == Place::Side {
                    super::SECTION_BAR
                } else {
                    LAYER_BAR
                };
                let title = if self.shared_media_page(&entry.page) {
                    "Shared media"
                } else {
                    kind.title()
                };
                let selection = self.render_media_selection(
                    super::ListId::Profile(place),
                    *kind,
                    bar,
                    window,
                    cx,
                );
                self.plain_bar(place, section, entry, title.into(), window, cx)
                    .children(selection)
            }
            InfoPage::Members { peer, admins } => {
                let channel = self
                    .chat_item(*peer)
                    .is_some_and(|c| c.kind == ChatKind::Channel);
                let title = match (admins, channel) {
                    (true, _) => "Administrators",
                    (false, true) => "Subscribers",
                    (false, false) => "Members",
                };
                self.plain_bar(place, section, entry, title.into(), window, cx)
            }
            InfoPage::Gifts(_) => self.plain_bar(place, section, entry, "Gifts".into(), window, cx),
            InfoPage::Songs(_) => {
                self.plain_bar(place, section, entry, "Playlist".into(), window, cx)
            }
            InfoPage::PollResults(_, _, poll) => {
                let quiz = self.poll_now(*poll).is_some_and(|p| p.quiz);
                let title = if quiz { "Quiz results" } else { "Poll results" };
                self.plain_bar(place, section, entry, title.into(), window, cx)
            }
            InfoPage::Posts(_, of) => {
                let title = match of {
                    PostsOf::Archive => "Story Archive",
                    _ => "Posted Stories",
                };
                self.plain_bar(place, section, entry, title.into(), window, cx)
            }
            InfoPage::Common(_) => {
                self.plain_bar(place, section, entry, "Groups in common".into(), window, cx)
            }
            InfoPage::Similar(peer) => {
                let bot = self
                    .chat_item(*peer)
                    .is_some_and(|c| c.kind == ChatKind::Bot);
                let title = if bot {
                    "Similar bots"
                } else {
                    "Similar channels"
                };
                self.plain_bar(place, section, entry, title.into(), window, cx)
            }
        };
        let round = place == Place::Layer && !section;
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .when(round, |d| d.rounded_t(px(BOX_RADIUS)).overflow_hidden())
            .occlude()
            .child(bar)
            .into_any_element()
    }

    /// `_back` (a section goes back to the chat with it).
    pub(super) fn back_button(
        &self,
        place: Place,
        section: bool,
        colors: (Color, Color),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = match place {
            Place::Layer => "info-back",
            Place::Side => "info-side-back",
        };
        self.icon_button(
            id,
            Icon::Back,
            (BACK_WIDTH, LAYER_BAR),
            Some((
                10.,
                ((LAYER_BAR - icons::style_size(Icon::Back).1) / 2.).floor(),
            )),
            ((6., 8.), 40.),
            colors,
            window,
            cx,
            move |this, window, cx| {
                if !this.info_back(place, window, cx) && section {
                    this.layers.hide_all();
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .into_any_element()
    }

    /// `_close`: the layer goes, the column goes; a section has none.
    pub(super) fn close_button(
        &self,
        place: Place,
        section: bool,
        colors: (Color, Color),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if section {
            return None;
        }
        let id = match place {
            Place::Layer => "info-close",
            Place::Side => "info-side-close",
        };
        Some(
            self.icon_button(
                id,
                Icon::InfoClose,
                (CLOSE_WIDTH, LAYER_BAR),
                None,
                ((4., 8.), 40.),
                colors,
                window,
                cx,
                move |this, _, cx| match place {
                    Place::Layer => this.layers.hide_all(),
                    Place::Side => this.set_side(false, cx),
                },
            )
            .into_any_element(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn info_cover(
        &self,
        place: Place,
        section: bool,
        (key, acts): (ProfileKey, Vec<CoverAct>),
        (width, height): (f32, f32),
        (_, full): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let round = place == Place::Layer && !section;
        let mut cover = div()
            .id("info-cover")
            .absolute()
            .top_0()
            .left_0()
            .w(gpui::px(width))
            .h(gpui::px(height))
            .overflow_hidden()
            .when(round, |d| d.rounded_t(px(BOX_RADIUS)))
            .bg(c(p.box_divider_bg));
        let Some(item) = self.info_item(key) else {
            return cover
                .children(self.close_button(
                    place,
                    section,
                    (p.box_title_close_fg, p.box_title_close_fg_over),
                    window,
                    cx,
                ))
                .into_any_element();
        };
        let view = self.info.views.get(&key);
        let look = self.info_look(view);
        let actions = !acts.is_empty();
        // `progressForHeight`: all of it goes into the bar before the buttons do.
        let min = lg(LAYER_BAR) + if actions { lg(COVER_ACTIONS) } else { 0. };
        let t = ((height - min) / (full - min).max(1.)).clamp(0., 1.);
        // The song and the balance: a row under the buttons, a part of the header
        // that goes first.
        let reserve = if actions { self.pills_reserve(key) } else { 0. };
        let reserved = (reserve * t).round();

        let photo = mix(PHOTO * 0.25, PHOTO, t);
        let photo_left = ((width - lg(photo)) / 2.).floor();
        let photo_top = mix(-lg(PHOTO * 0.25), lg(PHOTO_TOP), t);
        if let Some((center, edge)) = look.glow {
            let scale = window.scale_factor();
            let shift = reserve / 2.
                + lg(if actions {
                    GLOW_SHIFT
                } else {
                    GLOW_SHIFT_NO_ACTIONS
                });
            let glow = icons::glow_image(
                (width * scale).round() as u32,
                (full * scale).round() as u32,
                shift * scale,
                center,
                edge,
            );
            // Only the part in the folded header is painted: its own corners are
            // the header's.
            let radius = if round { px(BOX_RADIUS) } else { gpui::px(0.) };
            let from = ((full - height) / 2. * scale).round().max(0.) as i32;
            cover = cover.bg(edge).child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let size = glow.size(0);
                        let h = (f32::from(bounds.size.height) * scale).round() as i32;
                        let source = gpui::Bounds::new(
                            point(gpui::DevicePixels(0), gpui::DevicePixels(from)),
                            gpui::size(
                                size.width,
                                gpui::DevicePixels(h.min(size.height.0 - from).max(1)),
                            ),
                        );
                        let corners = gpui::Corners {
                            top_left: radius,
                            top_right: radius,
                            ..Default::default()
                        };
                        let _ = window.paint_image_cropped(bounds, corners, glow, 0, source);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
        }
        let worn = view.and_then(|v| v.info.collectible.as_ref());
        if let Some(id) = (worn.map(|w| w.pattern)).or_else(|| view.and_then(|v| v.info.pattern))
            && id != 0
            && t > 0.
        {
            cover = cover.children(self.cover_pattern(
                id,
                look.pattern,
                (photo_left, photo_top, lg(photo)),
                t,
            ));
        }
        if t > 0. {
            cover = cover.child(
                div()
                    .absolute()
                    .left(gpui::px(photo_left))
                    .top(gpui::px(photo_top.round()))
                    .child(match view.and_then(|v| v.topic.as_ref()) {
                        // `TopicIconView`: small, in the userpic's middle.
                        Some(topic) => {
                            let side = match topic.icon_emoji {
                                Some(_) => TOPIC_EMOJI,
                                None => TOPIC_ICON,
                            };
                            div()
                                .size(px(photo))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(self.topic_picture(topic, side, p.window_bold_fg, window))
                                .into_any_element()
                        }
                        // `openPhoto`.
                        None => match view.and_then(|v| v.info.photo.clone()) {
                            Some(full) => div()
                                .id("cover-userpic")
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_portrait(key.peer, full.clone(), window, cx);
                                }))
                                .child(self.chat_userpic(photo, &item))
                                .into_any_element(),
                            None => self.chat_userpic(photo, &item),
                        },
                    }),
            );
        }

        if key.topic.is_none() && t > 0. {
            let at = (photo_left, photo_top, lg(photo));
            cover = cover.children(self.pinned_gifts(place, key.peer, at, t, cx));
        }

        // The name with its badges and the status.
        let back = section || self.info_goes_back(place);
        let close = if section { 0. } else { lg(CLOSE_WIDTH) };
        let most_left = |x: f32| if back { lg(BACK_WIDTH) } else { lg(x) };
        let name = match view.and_then(|v| v.topic.as_ref()) {
            Some(topic) => topic.title.clone(),
            None => item.name.clone(),
        };
        let badge = if key.topic.is_some() {
            crate::bridge::PeerBadge::None
        } else {
            item.badge
        };
        let verification = item.verification.filter(|_| key.topic.is_none());
        let place_line = |own: f32, min_left: f32| {
            let left_most = mix(most_left(min_left), lg(ACTION_PADDING), t);
            let room = width - left_most - mix(close, lg(ACTION_PADDING), t);
            let own = own.min(room.max(0.));
            (mix(most_left(min_left), (width - own) / 2., t).floor(), own)
        };
        let name_w = text_width_emoji(window, &name, TITLE_FONT, FontWeight::SEMIBOLD).ceil()
            + 2.
            + self.badge_width(badge, window)
            + self
                .verification(verification, false, 2.)
                .map_or(0., |(_, w)| w);
        let (left, own) = place_line(name_w, TITLE_MIN.0);
        let font = scale::font(TITLE_FONT);
        cover = cover.child(
            div()
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(mix(lg(TITLE_MIN.1), lg(TITLE_TOP), t).round()))
                .w(gpui::px(own))
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if t >= 1. && own + 0.5 >= name_w {
                    gpui::transparent_black()
                } else {
                    gpui::Hsla::from(c(look.name))
                })
                .child(self.name_running(
                    (&name, badge, verification),
                    TITLE_FONT,
                    look.badges,
                    2.,
                    window,
                )),
        );
        // Open, the name can be selected (`FlatLabel::setSelectable`).
        let text_w = text_width_emoji(window, &name, TITLE_FONT, FontWeight::SEMIBOLD).ceil();
        if t >= 1. && own + 0.5 >= name_w {
            let before = self
                .verification(verification, false, 2.)
                .map_or(0., |(_, w)| w);
            let key = super::body::text_key(place, key, super::body::NAME);
            let look = (TITLE_FONT, true, look.name);
            let label = CoverLabel::Name;
            cover = cover.child(
                div()
                    .absolute()
                    .left(gpui::px(left + before))
                    .top(px(TITLE_TOP))
                    .w(gpui::px(text_w + 2.))
                    .child(self.selectable_label(key, &name, look, text_w + 2., label, window, cx)),
            );
        }
        // Our own status changes, another's says what it is.
        let status = match badge {
            crate::bridge::PeerBadge::Status { id, .. } => Some(Some(id)),
            crate::bridge::PeerBadge::Premium => Some(None),
            _ => None,
        };
        if let Some(status) = status {
            let badge_w = self.badge_width(badge, window);
            let top = mix(lg(TITLE_MIN.1), lg(TITLE_TOP), t).round();
            let at = (
                left + own - badge_w,
                top,
                badge_w,
                f32::from(font.line_height()),
            );
            let peer = key.peer;
            cover = cover.child(if self.me_peer() == Some(peer) {
                self.status_spot(crate::ui::status_panel::StatusSpot::Profile, at, cx)
            } else {
                div()
                    .id(gpui::SharedString::from(format!(
                        "status-{}",
                        place == Place::Side
                    )))
                    .absolute()
                    .left(gpui::px(at.0))
                    .top(gpui::px(at.1))
                    .w(gpui::px(at.2))
                    .h(gpui::px(at.3))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_status_box(peer, status);
                        cx.notify();
                    }))
                    .into_any_element()
            });
        }
        // The gift worn beside it opens.
        let worn = (view.and_then(|v| v.info.collectible.as_ref()))
            .filter(|_| self.me_peer() != Some(key.peer))
            .filter(|_| matches!(badge, crate::bridge::PeerBadge::Status { .. }));
        if let Some(worn) = worn {
            let slug = worn.slug.clone();
            let side = crate::custom_emoji::size_normal() as f32 / scale::get();
            let badge_w = self.badge_width(badge, window);
            cover = cover.child(
                div()
                    .id(gpui::SharedString::from(format!(
                        "worn-{}",
                        place == Place::Side
                    )))
                    .absolute()
                    .left(gpui::px(left + own - badge_w))
                    .top(gpui::px(mix(lg(TITLE_MIN.1), lg(TITLE_TOP), t).round()))
                    .w(gpui::px(side + lg(4.)))
                    .h(gpui::px(side.max(f32::from(font.line_height()))))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.ask_gift(slug.clone(), key.peer);
                    })),
            );
        }
        let (status, members) = self.info_status(key, &item);
        let status_w =
            text_width_emoji(window, &status, STATUS_FONT, FontWeight::NORMAL).ceil() + 2.;
        // The level before it goes with the photo.
        let rating = (view.and_then(|v| v.info.rating)).filter(|_| key.topic.is_none() && t > 0.);
        let level_w = rating.map_or(0., |_| lg(super::rating::WIDTH) * t);
        let (left, own) = place_line(status_w + level_w, STATUS_MIN.0);
        let status_top = mix(lg(STATUS_MIN.1), lg(STATUS_TOP), t).round();
        cover = cover.children(rating.map(|rating| {
            div()
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(status_top))
                .opacity(t)
                .child(self.rating_badge(place, key.peer, rating, look.level, window, cx))
        }));
        let (left, own) = (left + level_w, (own - level_w).max(0.));
        let font = scale::font(STATUS_FONT);
        let status_fg = if status == "online" {
            look.online
        } else {
            look.status
        };
        // `_forumButton`: a topic has a button to its group there.
        if key.topic.is_some() {
            let font = scale::font(GROUP_FONT);
            let arrow = icons::icon_width(Icon::MoreArrow, window);
            let wide = text_width_emoji(window, &item.name, GROUP_FONT, FontWeight::NORMAL).ceil();
            let around = lg(GROUP_PADDING) + lg(GROUP_ARROW) + arrow;
            let (left, own) = place_line(wide + 1. + around, STATUS_MIN.0);
            let fg = p.window_active_text_fg;
            cover = cover.child(
                div()
                    .id("info-topic-group")
                    .absolute()
                    .left(gpui::px(left))
                    .top(gpui::px(status_top))
                    .w(gpui::px(own))
                    .h(px(GROUP_HEIGHT))
                    .rounded(px(GROUP_RADIUS))
                    .bg(c(p.light_button_bg_over))
                    .px(px(GROUP_PADDING / 2.))
                    .flex()
                    .items_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(fg))
                    .cursor_pointer()
                    .child(
                        div()
                            .w(gpui::px((own - around).max(0.)))
                            .child(one_line(item.name.clone())),
                    )
                    .child(div().flex_none().ml(px(GROUP_ARROW)).child(icon(
                        Icon::MoreArrow,
                        fg,
                        window,
                    )))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_from_info(key.peer, None, window, cx);
                        cx.notify();
                    })),
            );
        }
        cover = cover.children(key.topic.is_none().then(|| {
            div()
                .id("info-status")
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(status_top))
                .w(gpui::px(own))
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(status_fg))
                .child(one_line(status))
                .when(members, |d| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let page = InfoPage::Members {
                                peer: key.peer,
                                admins: false,
                            };
                            this.push_page(place, page, cx);
                        }))
                })
        }));

        if actions {
            let height = height - reserved;
            cover = cover
                .child(self.cover_actions(place, key, &acts, &look, width, height, window, cx));
        }
        let pills_top = if actions {
            height - reserved - lg(ACTION_BOTTOM) + lg(super::pills::SKIP)
        } else {
            status_top + lg(super::pills::UNDER_STATUS)
        };
        let edge = look.glow.map(|(_, edge)| edge);
        cover = cover
            .children(self.cover_pills(place, key, edge, width, pills_top, t, window, cx))
            .children(self.badge_tip(key, &name, width, t, window));
        let colors = if look.glow.is_some() {
            (look.name, look.name)
        } else {
            (p.box_title_close_fg, p.box_title_close_fg_over)
        };
        cover
            .children(back.then(|| self.back_button(place, section, colors, window, cx)))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .children(self.close_button(place, section, colors, window, cx)),
            )
            .into_any_element()
    }

    /// `TopBar::paintAnimatedPattern`.
    fn cover_pattern(
        &self,
        id: i64,
        color: gpui::Hsla,
        (left, top, photo): (f32, f32, f32),
        t: f32,
    ) -> Vec<AnyElement> {
        let base = scale::get();
        let unit = lg(1.);
        let side = (lg(PATTERN) * base).round().max(1.) as u32;
        let strength = color.a;
        let color = gpui::Hsla { a: 1., ..color };
        let (acx, acy) = (left + photo / 2., top + photo / 2.);
        let points = pattern_points(left / unit, top / unit, photo / unit);
        points
            .into_iter()
            .filter_map(|(x, y, size_at, start, end)| {
                let gone = 1. - t;
                let shown = if gone <= start {
                    1.
                } else {
                    1. - ((gone - start) / (end - start)).clamp(0., 1.)
                };
                if shown <= 0. {
                    return None;
                }
                let (mut x, mut y) = (x * unit, (y - 12. * gone) * unit);
                let mut r = size_at / 2.;
                if shown < 1. {
                    x = acx + (x - acx) * shown;
                    y = acy + (y - acy) * shown;
                    r = PATTERN_MIN + (r - PATTERN_MIN) * shown;
                }
                let far = ((x - acx).hypot(y - acy) / (photo * 2.)).clamp(0., 1.);
                let under = top + photo + PATTERN_MIN * unit;
                let low = if y > under {
                    1. - ((y - under) / (56. * unit)).clamp(0., 1.)
                } else {
                    1.
                };
                let mut alpha = t * (1. - far) * 0.5 * low;
                if shown < 1. {
                    alpha *= shown;
                }
                let half = lg(PATTERN) / 2. * (r / (size_at / 2.));
                Some(
                    div()
                        .absolute()
                        .left(gpui::px(x - half))
                        .top(gpui::px(y - half))
                        .size(gpui::px(half * 2.))
                        .opacity(alpha * strength)
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    crate::custom_emoji::paint_still_in(
                                        id, side, bounds, color, window,
                                    );
                                },
                            )
                            .size_full(),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }

    /// `TopBarActionButton`s.
    #[allow(clippy::too_many_arguments)]
    fn cover_actions(
        &self,
        place: Place,
        key: ProfileKey,
        acts: &[CoverAct],
        look: &Look,
        width: f32,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (top, h) = actions_place(height);
        let shown = h / lg(ACTION);
        let count = acts.len() as f32;
        let room = width - 2. * lg(ACTION_PADDING) - (count - 1.) * lg(ACTION_SPACE);
        let own = (room / count).floor();
        let icon_shown = ((shown - ICON_FADE) / (1. - ICON_FADE)).clamp(0., 1.);
        let font = scale::font(ACTION_FONT);
        let shadow = !self.dark && look.glow.is_none();
        let side = lg(ACTION_ICON);
        let turned = self.mute_turned(key, acts);
        let button = |i: usize, act: CoverAct, cx: &mut Context<Self>| {
            let (label, glyph) = act.look();
            let id: gpui::SharedString =
                format!("info-act-{}-{act:?}", place == Place::Side).into();
            let over = self.button_hovered.as_ref() == Some(&id);
            let hover_id = id.clone();
            let press_id = id.clone();
            let left = lg(ACTION_PADDING) + i as f32 * (own + lg(ACTION_SPACE));
            let ripple = Rgba {
                a: 0.125,
                ..c(look.buttons)
            };
            div()
                .id(id.clone())
                .absolute()
                .left(gpui::px(left))
                .top(gpui::px(top))
                .w(gpui::px(own))
                .h(gpui::px(h))
                .rounded(px(BOX_RADIUS))
                .overflow_hidden()
                .opacity(shown)
                .bg(look.button_bg)
                .when(shadow, |d| {
                    d.shadow(vec![gpui::BoxShadow {
                        color: gpui::hsla(0., 0., 0., 0.12),
                        offset: point(gpui::px(0.), gpui::px(0.)),
                        blur_radius: gpui::px(lg(1.)),
                        spread_radius: gpui::px(0.),
                    }])
                })
                .cursor_pointer()
                .when(over, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded(px(BOX_RADIUS))
                            .bg(look.button_over),
                    )
                })
                .children(self.ripple_layer_rgba(&id, own, h, ripple, false))
                .when(icon_shown > 0., |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(gpui::px(((own - side) / 2.).floor()))
                            .top(px(ACTION_ICON_TOP))
                            .size(gpui::px(side))
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(icon_shown)
                            .child(match (act, turned) {
                                (CoverAct::Mute | CoverAct::Unmute, Some(since)) => {
                                    mute_animation(act == CoverAct::Unmute, since, look.buttons)
                                }
                                _ => icon(glyph, look.buttons, window).into_any_element(),
                            }),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .left(px(2.))
                        .right(px(2.))
                        // It goes up with the bottom of the button.
                        .top(gpui::px(lg(ACTION_TEXT_TOP) - (lg(ACTION) - h) / 2.))
                        .flex()
                        .justify_center()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .text_color(c(look.buttons))
                        .child(label),
                )
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.button_hovered = Some(hover_id.clone());
                    } else if this.button_hovered.as_ref() == Some(&hover_id) {
                        this.button_hovered = None;
                    }
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.press_button(press_id.clone(), (own / 2., h / 2.));
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.release_buttons();
                        cx.notify();
                    }),
                )
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                    this.release_buttons();
                    this.cover_clicked(key, act, e.position(), window, cx);
                    cx.notify();
                }))
        };
        let buttons: Vec<_> = acts
            .iter()
            .enumerate()
            .map(|(i, act)| button(i, *act, cx))
            .collect();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .children(buttons)
            .into_any_element()
    }

    fn cover_clicked(
        &mut self,
        key: ProfileKey,
        act: CoverAct,
        at: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let peer = key.peer;
        match act {
            CoverAct::Message => self.open_from_info(peer, None, window, cx),
            CoverAct::Join => {
                let _ = self.commands.send(Command::Join(peer));
            }
            CoverAct::Mute | CoverAct::Unmute => {
                let mute = act == CoverAct::Mute;
                if let Some(topic) = key.topic {
                    self.set_topic_muted(peer, topic, mute);
                    let _ = (self.commands).send(Command::SetTopicMuted { peer, topic, mute });
                    return;
                }
                // At once, the server agrees later.
                self.set_chat_muted(peer, mute);
                if let Some(view) = self.info.views.get_mut(&key) {
                    view.item.muted = mute;
                }
                let _ = self.commands.send(Command::SetMuted { peer, mute });
            }
            CoverAct::Discuss => {
                let linked = (self.info.views.get(&key))
                    .and_then(|v| v.linked.as_ref())
                    .map(|l| l.peer);
                if let Some(linked) = linked {
                    self.open_from_info(linked, None, window, cx);
                }
            }
            CoverAct::Leave => self.layers.show_layer(LayerBox::Leave(peer)),
            CoverAct::More => self.open_profile_menu(key, at),
            CoverAct::AddStory => self.add_story(cx),
            // Calls, gifts, editing and reports are sections of their own.
            CoverAct::Call
            | CoverAct::Manage
            | CoverAct::LiveStream
            | CoverAct::VideoChat
            | CoverAct::Gift
            | CoverAct::SetPhoto
            | CoverAct::EditInfo
            | CoverAct::Report => self.show_toast("This is not available yet.", None),
        }
    }

    /// At once, the server agrees later.
    fn set_topic_muted(&mut self, peer: PeerKey, topic: i32, muted: bool) {
        for view in self.info.views.values_mut() {
            if view.key.peer == peer
                && let Some(t) = view.topic.as_mut().filter(|t| t.id == topic)
            {
                t.muted = muted;
            }
        }
        let shown = (self.forum.as_mut()).filter(|f| f.peer == peer);
        if let Some(topics) = shown.and_then(|f| f.topics.as_mut())
            && let Some(t) = topics.iter_mut().find(|t| t.id == topic)
        {
            t.muted = muted;
        }
    }

    /// Since when the sound button turns (`TopBarActionButton::toggle`): from the
    /// change to the animation's end.
    fn mute_turned(&self, key: ProfileKey, acts: &[CoverAct]) -> Option<std::time::Instant> {
        let muted = acts.contains(&CoverAct::Unmute);
        if !muted && !acts.contains(&CoverAct::Mute) {
            return None;
        }
        let state = &self.info.muted;
        let since = match state.get() {
            Some((k, was, since)) if k == key => {
                if was == muted {
                    since
                } else {
                    Some(std::time::Instant::now())
                }
            }
            _ => None,
        };
        let length = |a: &tdr_lottie::Animation| a.frame_count() as f32 / a.frame_rate.max(1.);
        let since = since
            .filter(|s| mute_lottie(muted).is_some_and(|a| s.elapsed().as_secs_f32() < length(a)));
        state.set(Some((key, muted, since)));
        since
    }

    /// A chat opens in place of the profile.
    pub(in crate::ui) fn open_from_info(
        &mut self,
        peer: PeerKey,
        msg_id: Option<i32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.layers.hide_all();
        self.go_to_original(peer, msg_id, window, cx);
    }

    /// "More" (`Filler::fillProfileActions`).
    fn open_profile_menu(&mut self, key: ProfileKey, at: gpui::Point<gpui::Pixels>) {
        let Some(item) = self.info_item(key) else {
            return;
        };
        let peer = key.peer;
        let view = self.info.views.get(&key);
        let r = item.rights;
        let stub = |label: &str, icon: Icon| MenuEntry::action(label, icon, MenuAction::ChatStub);
        let mut e = Vec::new();
        let user = item.kind == ChatKind::User;
        let bot = item.kind == ChatKind::Bot;
        let channel = item.kind == ChatKind::Channel;
        let me = view.is_some_and(|v| v.me);
        if let Some(topic) = view.filter(|_| key.topic.is_some()) {
            let link = super::body::topic_link(topic).unwrap_or_default();
            let toast = if r.public {
                "Link copied to clipboard."
            } else {
                "This link will only work for members of this chat."
            };
            e.push(MenuEntry::action(
                "Copy Topic Link",
                Icon::MenuCopy,
                MenuAction::Copy(format!("https://{link}"), Some(toast)),
            ));
            if r.admin && !r.left {
                let closed = topic.topic.as_ref().is_some_and(|t| t.closed);
                e.push(stub("Edit Topic", Icon::MenuEdit));
                e.push(if closed {
                    stub("Reopen Topic", Icon::MenuRestore)
                } else {
                    stub("Close Topic", Icon::MenuBlock)
                });
            }
            if !r.noforwards {
                e.push(stub("Export topic history", Icon::MenuExport));
            }
            self.open_popup(PopupMenu::new(e, true, at).top_right_origin());
            return;
        }
        if me {
            e.push(stub("Share this contact", Icon::MenuShare));
        }
        if user && let Some(v) = view.filter(|v| !v.deleted && !v.me) {
            if v.contact {
                e.push(stub("Edit contact", Icon::MenuEdit));
            } else {
                e.push(MenuEntry::action(
                    "Add to contacts",
                    Icon::MenuInvite,
                    MenuAction::Profile(ProfileAct::AddContact(peer)),
                ));
            }
            e.push(stub("Share this contact", Icon::MenuShare));
        }
        if !user && !bot {
            if r.admin && !r.left {
                let label = if channel {
                    "Manage Channel"
                } else {
                    "Manage group"
                };
                e.push(stub(label, Icon::MenuManage));
            }
            if view.is_some_and(|v| v.linked.is_some()) {
                let label = if channel {
                    "View discussion"
                } else {
                    "View channel"
                };
                e.push(MenuEntry::action(
                    label,
                    Icon::MenuDiscussion,
                    MenuAction::Profile(ProfileAct::Linked(peer)),
                ));
            }
        }
        if !r.noforwards {
            e.push(stub("Export chat history", Icon::MenuExport));
        }
        if (user || bot)
            && let Some(v) = view.filter(|v| !v.deleted && !v.me)
        {
            let label = match (bot, v.info.blocked) {
                (false, false) => "Block user",
                (false, true) => "Unblock user",
                (true, false) => "Stop and block bot",
                (true, true) => "Restart bot",
            };
            let action = MenuAction::Profile(ProfileAct::Block(peer, !v.info.blocked));
            e.push(if v.info.blocked {
                MenuEntry::action(label, Icon::MenuBlock, action)
            } else {
                MenuEntry::attention(label, Icon::MenuBlock, action)
            });
            if user && v.contact {
                e.push(MenuEntry::attention(
                    "Delete contact",
                    Icon::MenuDelete,
                    MenuAction::Profile(ProfileAct::DeleteContact(peer)),
                ));
            }
        }
        if !user && !bot {
            if !r.creator {
                e.push(stub("Report", Icon::MenuReport));
            }
            if !r.left {
                let label = if channel {
                    "Leave channel"
                } else {
                    "Leave group"
                };
                e.push(MenuEntry::attention(
                    label,
                    Icon::MenuLeave,
                    MenuAction::Chat(ChatAct::Leave(peer)),
                ));
            }
        }
        self.open_popup(PopupMenu::new(e, true, at).top_right_origin());
    }

    /// The width a badge takes after a name (`name_with_badge`).
    pub(in crate::ui) fn badge_width(
        &self,
        badge: crate::bridge::PeerBadge,
        window: &Window,
    ) -> f32 {
        use crate::bridge::PeerBadge as B;
        let status = crate::custom_emoji::size_normal() as f32 / scale::get() + lg(4.);
        match badge {
            B::None => 0.,
            B::Verified => icons::icon_width(Icon::VerifiedStar, window),
            B::Premium => icons::icon_width(Icon::PremiumStar, window),
            B::Status { verified, .. } => {
                status
                    + if verified {
                        icons::icon_width(Icon::VerifiedStar, window)
                    } else {
                        0.
                    }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_follow_the_original() {
        use CoverAct as A;
        let user = ActsOf {
            user: true,
            calls: true,
            gifts: true,
            ..Default::default()
        };
        assert_eq!(cover_acts(user), [A::Message, A::Mute, A::Call, A::More]);
        // The column has no calls and no menu.
        let side = ActsOf { side: true, ..user };
        assert_eq!(cover_acts(side), [A::Message, A::Mute, A::Gift]);
        let channel = ActsOf {
            channel: true,
            out: true,
            discussion: true,
            ..Default::default()
        };
        assert_eq!(cover_acts(channel), [A::Join, A::Mute, A::Discuss, A::More]);
        let group = ActsOf {
            muted: true,
            ..Default::default()
        };
        assert_eq!(cover_acts(group), [A::Unmute, A::Leave, A::More]);
        let me = ActsOf {
            user: true,
            me: true,
            ..Default::default()
        };
        assert_eq!(cover_acts(me), [A::Message, A::More]);
    }
}
