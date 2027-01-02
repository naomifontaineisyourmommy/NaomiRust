//! tdesktop's `LayerStackWidget`: the main menu sliding in from the left, a
//! "special layer" (Settings, `Info::LayerWidget`) and a box on top (About, the
//! logout confirmation), over a dim background.
//!
//! Animations follow `LayerStackWidget::BackgroundWidget`: everything takes
//! `boxDuration` (200 ms); the menu's visible width goes with easeOutCirc and it
//! shows its right part as it slides; boxes fade (linear); the dim fades in with
//! easeOutCirc and out linearly; a box showing while the menu hides is moved right
//! by half the menu's visible width.

use gpui::{
    AnyElement, BoxShadow, Context, FontWeight, HighlightStyle, InteractiveElement,
    InteractiveText, IntoElement, MouseButton, ParentElement, StatefulInteractiveElement, Styled,
    StyledText, UnderlineStyle, Window, div, hsla, point, prelude::FluentBuilder,
};
use tdr_theme::Color;

use super::{MainView, TITLE_HEIGHT, c, main_menu::MENU_WIDTH, text_width};
use crate::anim::{self, Simple};
use crate::icons::Icon;
use crate::scale::{self, lg, px};

/// `boxDuration`.
const DURATION: f32 = 200.;
/// `boxRadius`.
pub(super) const BOX_RADIUS: f32 = 8.;
/// `boxWidth`, `boxPadding`, `boxLabelStyle`'s line height.
const BOX_WIDTH: f32 = 320.;
const BOX_PADDING: [f32; 4] = [24., 14., 24., 8.];
const BOX_LABEL_LINE: f32 = 22.;
/// `defaultBox`: margin top, the buttons' padding (left, top, right, bottom) and height.
const BOX_MARGIN_TOP: f32 = 10.;
/// `DeleteChatBox`: `mainMenuUserpic`, `defaultBoxCheckbox.textPosition.x` between
/// it and the name, `defaultVerticalListSkip`.
const LEAVE_USERPIC: f32 = 48.;
const LEAVE_TITLE_SKIP: f32 = 12.;
pub(super) const LIST_SKIP: f32 = 6.;
const BUTTON_PADDING: [f32; 4] = [6., 10., 10., 10.];
pub(super) const BUTTON_HEIGHT: f32 = 34.;
/// `defaultBoxButton`: `width: -30px` (text plus 30), `textTop`, 14 px semibold.
const BUTTON_TEXT_PAD: f32 = 30.;
const BUTTON_TEXT_TOP: f32 = 7.;
const BUTTON_FONT: f32 = 14.;
/// `buttonRadius`.
const BUTTON_RADIUS: f32 = 4.;
/// `boxTitlePosition`, `boxTitleHeight`, `boxTitleFont`.
pub(super) const TITLE_POSITION: (f32, f32) = (24., 13.);
const TITLE_HEIGHT_BOX: f32 = 48.;
pub(super) const TITLE_FONT: f32 = 16.;
/// `aboutWidth`, `aboutTopSkip`, `aboutSkip`, `aboutLabel` (13 px, 22 px lines),
/// `boxRowPadding`.
const ABOUT_WIDTH: f32 = 390.;
const ABOUT_TOP_SKIP: f32 = 19.;
const ABOUT_SKIP: f32 = 14.;
const ABOUT_LINE: f32 = 22.;
/// The About box's picture comes and goes this long, in seconds (ours).
const PICTURE_FADE: f32 = 0.2;
/// `Info::LayerWidget::MinimalSupportedWidth`: `infoMinimalWidth` and
/// `infoMinimalLayerMargin` at both sides.
pub(super) const INFO_MINIMAL_WIDTH: f32 = 324. + 2. * 48.;
const ROW_PADDING: f32 = 24.;

/// The special layer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Special {
    Settings,
    /// The login's settings (`Settings::LayerWidget` over the intro).
    IntroSettings,
    /// "Downloads" (`Info::Downloads`, `ui/downloads.rs`).
    Downloads,
    /// A profile (`Info::LayerWidget`, `ui/info.rs`).
    Profile,
}

/// A box over everything.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum LayerBox {
    /// An answer of ours for a poll (`ui/polls.rs`).
    PollOption,
    StopPoll,
    /// How a giveaway works or how it ended (`ui/cards.rs`).
    Giveaway,
    /// A phone number or a username bought on Fragment (`info/nft.rs`).
    Bought,
    /// What a rating is made of.
    Rating(tdr_data::tdr_storage::PeerKey),
    /// A person's public wallet.
    WalletCard(tdr_data::tdr_storage::PeerKey),
    /// About a person's emoji status.
    Status,
    /// Stars given or received (`GiftedCreditsBox`).
    GiftedStars,
    /// A transaction of Stars, a subscription, the packages and the friends to give
    /// them to (`ui/stars.rs`).
    StarEntry,
    StarSubscription,
    StarPackages,
    StarFriends,
    /// A program of a mini app, its link and leaving it (`ui/star_ref.rs`).
    StarRefJoin,
    StarRefLink,
    StarRefRevoke,
    /// The QR code of a profile.
    Qr(tdr_data::tdr_storage::PeerKey),
    /// "Open this link?" (`Layers::open_link`).
    OpenLink,
    About,
    /// "Are you sure you want to log out?" for this account.
    LogOut(u32),
    /// The login's country list.
    Countries,
    /// "Are you sure you want to leave this group?" (`DeleteChatBox`).
    Leave(tdr_data::tdr_storage::PeerKey),
    /// "Do you want to reset recent emoji?" (the emoji panel's menu).
    ResetRecentEmoji,
    /// An emoji set (`MainView::emoji_set_box`).
    EmojiSet,
    /// "Send GIF with caption" (`MainView::gif_caption`).
    GifCaption,
    /// "Remove "<set>"?" (`MainView::emoji_set_removing`).
    RemoveEmojiSet,
    /// "Send message as..." for a chat (`Ui::ChooseSendAsBox`).
    SendAs(tdr_data::tdr_storage::PeerKey),
    /// "Transcription" (`DictationBox`, `ui/dictation.rs`).
    Transcription,
    /// `ChooseMediaDeviceBox` of a kind (`ui/devices.rs`).
    ChooseDevice(tdr_devices::Kind),
    /// A community's box (`ui/community.rs`).
    Community(tdr_data::tdr_storage::PeerKey),
    /// "Do you want to join ...?" (`ShowCommunityChatJoinConfirm`), over the box.
    CommunityJoin,
    /// "Ungroup Chats" of a community's row.
    Ungroup(tdr_data::tdr_storage::PeerKey),
    /// "Private by Design" (`DictationInfoBox`), over the Transcription box.
    DictationInfo,
    /// "Delete the downloaded speech models?", over the Transcription box.
    DeleteSpeechModels,
    /// "Do you want to stop recording and discard your voice message?"
    /// (`VoiceRecordBar::showDiscardBox`).
    DiscardRecording,
    /// The AI Editor (`ComposeAiBox`, `ui/ai_compose.rs`).
    AiCompose,
    /// "Do you want to block ...?" (`MainView::info.asked`).
    InfoBlock,
    /// "Are you sure you want to delete ... from your contact list?".
    InfoDeleteContact,
    /// A gift of a profile and the boxes over it (`ui/info/gift_box.rs`).
    Gift,
    GiftValue,
    GiftTraits,
    ShortInfo,
    /// Its language list (`ChooseLanguageBox`), over the AI Editor.
    AiLanguage,
    /// "New Style" (`CreateAiToneBox`), over the AI Editor.
    AiNewStyle,
    /// "Style Icon" (`ChooseToneIconBox`), over "New Style".
    AiToneIcon,
    /// "Cocoon" (`AboutCocoonBox`), over the AI Editor.
    Cocoon,
    /// "Delete Style" / "Remove Style" (`ConfirmDeleteAiTone`).
    AiDeleteTone,
    /// The apply hotkey's recorder (ours: tdesktop opens Shortcuts).
    AiHotkey,
    /// A style by its link (`PreviewAiToneBox`).
    AiPreviewTone,
    /// "Do you want to delete this message?" (`MainView::deleting`).
    DeleteMessages,
    /// "Share to" (`MainView::share_box`).
    Share,
    /// "Forward to…" (`MainView::forward_box`).
    Forward,
    /// "Show messages from" (`SearchUi::from_box`).
    SearchFrom,
    /// The calendar over the chat (`SearchUi::calendar`).
    Calendar,
    /// Its month and year (`FillMonthYearPicker`), back to it when closed.
    CalendarMonth,
    /// "Clear history" for the days chosen in the calendar.
    CalendarClear,
    /// "Forward Messages" (`MainView::forward_options`).
    ForwardOptions,
    /// "Cancel editing?".
    CancelEdit,
    /// "Do you want to delete this file?" (the Downloads).
    DeleteDownloads,
    /// "Do you want to clear your search history?"
    ClearRecent,
    /// "Remove all & Disable" of the frequent contacts.
    DisableTop,
    /// "Are you sure you want to open it?" (`LaunchWithWarning`).
    LaunchFile,
    /// Pin or unpin a message (`PinMessageBox`).
    Pin {
        peer: tdr_data::tdr_storage::PeerKey,
        id: i32,
        unpin: bool,
    },
}

/// A page of Settings (`Settings::Type`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Page {
    Main,
    /// "NaomiRust Settings" (our own section).
    Naomi,
    /// "Speakers and Camera" (`Settings::Calls`).
    Calls,
    /// "Telegram Premium" (`Settings::Premium`, its own top bar).
    Premium,
    /// "Telegram Stars" (`Settings::Credits`, `ui/stars.rs`).
    Stars,
    /// "Stars Balance" (`Info::BotEarn`, `ui/star_chart.rs`).
    StarsStats,
    /// "Affiliate Programs" (`Info::BotStarRef::Join`, `ui/star_ref.rs`).
    Affiliate,
}

impl Page {
    /// It has a cover in place of the top bar.
    pub fn covered(self) -> bool {
        matches!(self, Self::Premium | Self::Stars | Self::Affiliate)
    }
}

/// `LayerStackWidget::BackgroundWidget::Action`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    ShowMainMenu,
    ShowSpecial(Special),
    ShowLayer(LayerBox),
    HideLayer,
    HideAll,
}

#[derive(Default)]
pub(super) struct Layers {
    menu: bool,
    special: Option<Special>,
    layer: Option<LayerBox>,
    /// Since when the box is open (its own animations begin then).
    layer_since: Option<std::time::Instant>,
    /// The AI Editor is under its language, "New Style" or "Cocoon" box.
    pub ai_editor_open: bool,
    /// The box "Share to" was opened from (`LayerOption::KeepOther`).
    under_share: Option<LayerBox>,
    /// The packages stand over the list of friends and go back to it.
    pub(super) packages_from_friends: bool,
    /// Still drawn while they fade out.
    special_drawn: Option<Special>,
    layer_drawn: Option<LayerBox>,
    a_menu: Option<Simple>,
    a_special: Option<Simple>,
    a_layer: Option<Simple>,
    a_bg: Option<Simple>,
    /// The link under the mouse in a label: (label, link index).
    pub link_hover: Option<(&'static str, usize)>,
    pub settings_scroll: gpui::ScrollHandle,
    pub community_scroll: gpui::ScrollHandle,
    /// The pages Settings went through (`Info::WrapWidget`'s stack; the last
    /// is shown, back goes to the one before), the slide between two pages
    /// (start, the page left, forward), and the pages' heights at their last
    /// frames.
    pub pages: std::cell::RefCell<Vec<Page>>,
    pub page_slide: std::cell::Cell<Option<(std::time::Instant, Page, bool)>>,
    pub page_heights: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<Page, f32>>>,
    /// Where the Settings rows start in the window (for their ripples), and their width.
    pub settings_left: std::cell::Cell<f32>,
    pub settings_width: std::cell::Cell<f32>,
    /// The apple of the About box's picture (`kira`).
    pub apple: std::cell::RefCell<super::kira::Apple>,
    /// Whether the About box has room for the picture, and since when it is so
    /// (`None`: as it opened).
    pub about_fits: std::cell::Cell<Option<(bool, Option<std::time::Instant>)>>,
    /// The address "Open this link?" asks about.
    pub open_link: Option<String>,
}

impl Layers {
    fn shown(&self) -> bool {
        self.menu || self.special.is_some() || self.layer.is_some()
    }

    pub fn menu_open(&self) -> bool {
        self.menu
    }

    pub fn any(&self) -> bool {
        self.shown()
    }

    /// `BackgroundWidget::startAnimation`.
    fn start(&mut self, action: Action) {
        let was_shown = self.shown();
        let fade = |on: bool| {
            Some(Simple::new(
                f32::from(!on),
                f32::from(on),
                DURATION,
                anim::linear,
            ))
        };
        let menu = match action {
            Action::ShowMainMenu => true,
            Action::HideLayer => self.menu,
            _ => false,
        };
        if menu != self.menu {
            self.menu = menu;
            self.a_menu = Some(Simple::new(
                f32::from(!menu),
                f32::from(menu),
                DURATION,
                anim::ease_out_circ,
            ));
        }
        let special = match action {
            Action::ShowSpecial(s) => Some(s),
            Action::ShowMainMenu | Action::HideAll => None,
            _ => self.special,
        };
        if special.is_some() != self.special.is_some() {
            self.a_special = fade(special.is_some());
        }
        if special.is_some() {
            self.special_drawn = special;
        }
        self.special = special;
        let layer = match action {
            Action::ShowLayer(b) => Some(b),
            Action::ShowSpecial(_) => self.layer,
            _ => None,
        };
        if layer.is_some() != self.layer.is_some() {
            self.a_layer = fade(layer.is_some());
            // The wallet's card goes back into its pill meanwhile.
            if let (Some(LayerBox::WalletCard(_)), Some(a)) = (self.layer, &mut self.a_layer) {
                *a = Simple::new(1., 0., super::info::WALLET_CLOSING, anim::linear);
            }
        }
        if layer.is_some() {
            self.layer_drawn = layer;
        }
        self.layer = layer;
        // `checkWasShown`: hiding fades the dim linearly, matching the boxes.
        if self.shown() != was_shown {
            self.a_bg = Some(Simple::new(
                f32::from(was_shown),
                f32::from(!was_shown),
                DURATION,
                if was_shown {
                    anim::linear
                } else {
                    anim::ease_out_circ
                },
            ));
        }
        self.link_hover = None;
    }

    pub fn show_main_menu(&mut self) {
        self.start(Action::ShowMainMenu);
    }

    pub fn show_special(&mut self, special: Special) {
        if self.special != Some(special) {
            self.settings_scroll = gpui::ScrollHandle::new();
            *self.pages.borrow_mut() = vec![Page::Main];
            self.page_slide.set(None);
        }
        self.start(Action::ShowSpecial(special));
    }

    /// The page Settings shows.
    pub fn page(&self) -> Page {
        self.pages.borrow().last().copied().unwrap_or(Page::Main)
    }

    /// A page before this one to go back to.
    pub fn can_go_back(&self) -> bool {
        self.pages.borrow().len() > 1
    }

    /// Settings shown or not.
    pub fn settings_shown(&self) -> bool {
        self.special == Some(Special::Settings)
    }

    /// The special layer shown.
    pub(super) fn special(&self) -> Option<Special> {
        self.special
    }

    /// The same, also while it fades out.
    pub(super) fn special_drawn(&self) -> Option<Special> {
        self.special_drawn
    }

    /// The wallet's card is there or goes away.
    pub(super) fn wallet_drawn(&self) -> bool {
        matches!(self.layer_drawn, Some(LayerBox::WalletCard(_)))
    }

    /// This box is on top.
    pub(super) fn shows(&self, layer: LayerBox) -> bool {
        self.layer == Some(layer)
    }

    pub fn show_layer(&mut self, layer: LayerBox) {
        if layer == LayerBox::About {
            *self.apple.borrow_mut() = Default::default();
            self.about_fits.set(None);
        }
        if layer != LayerBox::Share {
            self.under_share = None;
        } else if self.layer != Some(LayerBox::Share) {
            self.under_share = self.layer;
        }
        self.layer_since = Some(std::time::Instant::now());
        self.start(Action::ShowLayer(layer));
    }

    /// Milliseconds since the box has opened.
    pub fn layer_time(&self) -> f32 {
        self.layer_since
            .map_or(f32::MAX, |at| at.elapsed().as_secs_f32() * 1000.)
    }

    /// The box shown now.
    pub fn current_box(&self) -> Option<LayerBox> {
        self.layer
    }

    /// Closes the box; a box shown over the Transcription box goes back to it
    /// (the layer stack keeps one box here).
    pub(super) fn layer_shown(&self, layer: LayerBox) -> bool {
        self.layer == Some(layer)
    }

    pub fn hide_layer(&mut self) {
        if self.layer == Some(LayerBox::Share)
            && let Some(under) = self.under_share.take()
        {
            self.start(Action::ShowLayer(under));
            return;
        }
        if matches!(
            self.layer,
            Some(LayerBox::DictationInfo | LayerBox::DeleteSpeechModels)
        ) {
            self.start(Action::ShowLayer(LayerBox::Transcription));
            return;
        }
        if matches!(
            self.layer,
            Some(
                LayerBox::AiLanguage
                    | LayerBox::AiNewStyle
                    | LayerBox::Cocoon
                    | LayerBox::AiDeleteTone
                    | LayerBox::AiHotkey
            )
        ) && self.ai_editor_open
        {
            self.start(Action::ShowLayer(LayerBox::AiCompose));
            return;
        }
        if matches!(
            self.layer,
            Some(LayerBox::CalendarMonth | LayerBox::CalendarClear)
        ) {
            self.start(Action::ShowLayer(LayerBox::Calendar));
            return;
        }
        if matches!(
            self.layer,
            Some(LayerBox::GiftValue | LayerBox::GiftTraits | LayerBox::ShortInfo)
        ) {
            self.start(Action::ShowLayer(LayerBox::Gift));
            return;
        }
        if self.layer == Some(LayerBox::StarPackages) && self.packages_from_friends {
            self.packages_from_friends = false;
            self.start(Action::ShowLayer(LayerBox::StarFriends));
            return;
        }
        if self.layer == Some(LayerBox::AiToneIcon) {
            self.start(Action::ShowLayer(LayerBox::AiNewStyle));
            return;
        }
        self.start(Action::HideLayer);
    }

    /// The box goes, and the one it stands on.
    pub(super) fn hide_with_parent(&mut self) {
        self.start(Action::HideLayer);
    }

    /// The community whose box is shown.
    pub fn community(&self) -> Option<tdr_data::tdr_storage::PeerKey> {
        match self.layer {
            Some(LayerBox::Community(peer)) => Some(peer),
            _ => None,
        }
    }

    /// The box shown (or showing).
    pub fn current(&self) -> Option<LayerBox> {
        self.layer
    }

    /// The box drawn (also while it fades out).
    pub fn drawn(&self) -> Option<LayerBox> {
        self.layer_drawn
    }

    /// The box goes, whichever it is (Settings stay).
    pub fn close_box(&mut self) {
        if self.layer.is_some() {
            self.start(Action::HideLayer);
        }
    }

    pub fn hide_all(&mut self) {
        if self.shown() {
            self.start(Action::HideAll);
        }
    }

    /// `hideCurrent`: the box, or else everything.
    pub fn hide_current(&mut self) {
        if self.layer.is_some() {
            self.hide_layer();
        } else {
            self.hide_all();
        }
    }

    /// Gone at once (the window shows something else).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn animating(&self) -> bool {
        [&self.a_menu, &self.a_special, &self.a_layer, &self.a_bg]
            .iter()
            .any(|a| a.as_ref().is_some_and(Simple::animating))
    }

    fn menu_progress(&self) -> f32 {
        anim::value(&self.a_menu, f32::from(self.menu))
    }

    fn special_opacity(&self) -> f32 {
        anim::value(&self.a_special, f32::from(self.special.is_some()))
    }

    fn layer_opacity(&self) -> f32 {
        anim::value(&self.a_layer, f32::from(self.layer.is_some()))
    }

    fn bg_opacity(&self) -> f32 {
        anim::value(&self.a_bg, f32::from(self.shown()))
    }

    /// Drops what has faded out.
    fn settle(&mut self) {
        if self.special.is_none() && !self.a_special.is_some_and(|a| a.animating()) {
            self.special_drawn = None;
        }
        if self.layer.is_none() && !self.a_layer.is_some_and(|a| a.animating()) {
            self.layer_drawn = None;
        }
    }
}

/// A piece of a label: text, and what it opens when it is a link.
pub(super) enum Part {
    Text(&'static str),
    Link(String, LinkTarget),
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum LinkTarget {
    /// Opened without a question (`UrlClickHandler`).
    Plain(String),
    Url(String),
    About,
    /// Copies the link with "Link copied to clipboard." (`lng_username_copied`).
    CopyLink(String),
    /// Looks like a link, does nothing yet (its box comes later).
    None,
}

/// The repository's pages (every link to the repository is made here).
pub(super) fn repo_url(path: &str) -> String {
    if path.is_empty() {
        crate::REPO_URL.to_string()
    } else {
        format!("{}/{path}", crate::REPO_URL)
    }
}

/// The boxRoundShadow look (`round_shadow_box_*`, 10 px around).
pub(super) fn box_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: hsla(0., 0., 0., 0.2),
        offset: point(gpui::px(0.), gpui::px(lg(1.))),
        blur_radius: gpui::px(lg(10.)),
        spread_radius: gpui::px(0.),
    }]
}

impl MainView {
    pub(super) fn toggle_main_menu(&mut self) {
        if self.layers.menu_open() {
            self.layers.hide_all();
        } else {
            self.layers.show_main_menu();
        }
    }

    /// A `FlatLabel` with links: wrapped at `width`, links in `link` and underlined
    /// under the mouse, clicks open them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn linked_label(
        &self,
        id: &'static str,
        parts: Vec<Part>,
        width: Option<f32>,
        size: f32,
        line: Option<f32>,
        weight: FontWeight,
        (fg, link): (Color, Color),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut text = String::new();
        let mut ranges = Vec::new();
        let mut targets = Vec::new();
        for part in parts {
            match part {
                Part::Text(t) => text.push_str(t),
                Part::Link(t, target) => {
                    let start = text.len();
                    text.push_str(&t);
                    ranges.push(start..text.len());
                    targets.push(target);
                }
            }
        }
        let hovered = self
            .layers
            .link_hover
            .filter(|(label, _)| *label == id)
            .map(|(_, i)| i);
        let highlights: Vec<_> = ranges
            .iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    r.clone(),
                    HighlightStyle {
                        color: Some(c(link).into()),
                        underline: (hovered == Some(i)).then(|| UnderlineStyle {
                            thickness: gpui::px(lg(1.)),
                            color: Some(c(link).into()),
                            wavy: false,
                        }),
                        ..Default::default()
                    },
                )
            })
            .collect();
        let styled = StyledText::new(text).with_highlights(highlights);
        let view = cx.entity().downgrade();
        let hover_view = view.clone();
        let hover_ranges = ranges.clone();
        let label = InteractiveText::new(id, styled)
            .on_click(ranges, move |i, window, cx| {
                let target = targets[i].clone();
                let _ = view.update(cx, |this, cx| this.open_link_target(target, window, cx));
            })
            .on_hover(move |ix, _, _, cx| {
                let over = ix.and_then(|ix| hover_ranges.iter().position(|r| r.contains(&ix)));
                let _ = hover_view.update(cx, |this, cx| {
                    let now = over.map(|i| (id, i));
                    let mine = this.layers.link_hover.is_some_and(|(l, _)| l == id);
                    if this.layers.link_hover != now && (now.is_some() || mine) {
                        this.layers.link_hover = now;
                        cx.notify();
                    }
                });
            });
        let font = scale::font(size);
        div()
            .id(gpui::SharedString::from(format!("{id}-label")))
            .when_some(width, |d, w| d.w(gpui::px(w)))
            .text_size(font.size)
            .line_height(line.map_or(font.line_height(), px))
            .font_weight(weight)
            .text_color(c(fg))
            .child(label)
            // The text reports no hover when the mouse leaves it: the label does.
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if !*hovered && this.layers.link_hover.is_some_and(|(l, _)| l == id) {
                    this.layers.link_hover = None;
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    fn open_link_target(
        &mut self,
        target: LinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            LinkTarget::Plain(url) => cx.open_url(&url),
            LinkTarget::Url(url) => self.open_hidden_url(&url, window, cx),
            LinkTarget::About => self.layers.show_layer(LayerBox::About),
            LinkTarget::CopyLink(link) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(link));
                self.show_toast(
                    "Link copied to clipboard.",
                    Some(crate::toast::ToastIcon::Copy),
                );
            }
            LinkTarget::None => {}
        }
        cx.notify();
    }

    /// A `RoundButton` of a box (`defaultBoxButton` / `attentionBoxButton`).
    pub(super) fn box_button(
        &self,
        id: &'static str,
        text: &'static str,
        attention: bool,
        window: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let over = self
            .button_hovered
            .as_ref()
            .is_some_and(|h| h.as_ref() == id);
        let (fg, fg_over, bg_over, ripple) = if attention {
            (
                p.attention_button_fg,
                p.attention_button_fg_over,
                p.attention_button_bg_over,
                p.attention_button_bg_ripple,
            )
        } else {
            (
                p.light_button_fg,
                p.light_button_fg_over,
                p.light_button_bg_over,
                p.light_button_bg_ripple,
            )
        };
        let w = text_width(window, text, BUTTON_FONT, FontWeight::SEMIBOLD) + lg(BUTTON_TEXT_PAD);
        let h = lg(BUTTON_HEIGHT);
        let font = scale::font(BUTTON_FONT);
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .rounded(px(BUTTON_RADIUS))
            .overflow_hidden()
            .bg(c(if over { bg_over } else { p.light_button_bg }))
            .cursor_pointer()
            .children(self.ripple_layer(id, w, h, ripple, false))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(BUTTON_TEXT_TOP))
                    .flex()
                    .justify_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(if over { fg_over } else { fg }))
                    .child(text),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.button_hovered = Some(id.into());
                } else if this
                    .button_hovered
                    .as_ref()
                    .is_some_and(|h| h.as_ref() == id)
                {
                    this.button_hovered = None;
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let _ = e;
                    this.press_button(id.into(), (w / 2., h / 2.));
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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.release_buttons();
                on_click(this, window, cx);
                cx.notify();
            }))
    }

    /// A box's frame: its background, rounding, shadow, and the buttons row.
    pub(super) fn box_frame(
        &self,
        width: f32,
        body: gpui::Div,
        buttons: Vec<gpui::Stateful<gpui::Div>>,
    ) -> gpui::Stateful<gpui::Div> {
        self.box_frame_aligned(width, body, buttons, false)
    }

    /// [`Self::box_frame`] with the buttons at the left when `left` (About:
    /// the picture takes the right).
    pub(super) fn box_frame_aligned(
        &self,
        width: f32,
        body: gpui::Div,
        buttons: Vec<gpui::Stateful<gpui::Div>>,
        left: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let [bl, bt, br, bb] = BUTTON_PADDING;
        let row = div()
            .flex_none()
            .flex()
            .pt(px(bt))
            .pb(px(bb))
            .h(px(bt + BUTTON_HEIGHT + bb));
        let mut row = if left {
            row.flex_row().pl(px(br))
        } else {
            row.flex_row_reverse().pr(px(br))
        };
        for (i, b) in buttons.into_iter().enumerate() {
            row = row.child(match (i > 0, left) {
                (true, true) => b.ml(px(bl)),
                (true, false) => b.mr(px(bl)),
                _ => b,
            });
        }
        div()
            .id("layer-box")
            .occlude()
            // Wider than the window it goes past both edges.
            .flex_none()
            .w(px(width))
            .flex()
            .flex_col()
            .bg(c(p.box_bg))
            .rounded(px(BOX_RADIUS))
            .shadow(box_shadow())
            // Clicks inside stay in the box (`LayerWidget::mousePressEvent`).
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(body)
            .child(row)
    }

    /// `AboutBox`, about this client.
    fn render_about(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        // Wider than `aboutWidth` for the picture, the text as wide as there.
        let room = f32::from(window.viewport_size().width) >= lg(super::kira::BOX_WIDTH);
        let shown = self.about_picture_shown(room, window);
        let width = ABOUT_WIDTH + (super::kira::BOX_WIDTH - ABOUT_WIDTH) * shown;
        let text_w = lg(ABOUT_WIDTH) - 2. * lg(ROW_PADDING);
        let title_font = scale::font(TITLE_FONT);
        let label = |this: &Self, id, parts, cx: &mut Context<Self>| {
            div()
                .pl(px(ROW_PADDING))
                .pb(px(ABOUT_SKIP))
                .child(this.linked_label(
                    id,
                    parts,
                    Some(text_w),
                    13.,
                    Some(ABOUT_LINE),
                    FontWeight::NORMAL,
                    (p.window_fg, p.window_active_text_fg),
                    cx,
                ))
        };
        let version = format!("version {} x64", env!("CARGO_PKG_VERSION"));
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(TITLE_HEIGHT_BOX))
                    .pl(px(TITLE_POSITION.0))
                    .pt(px(TITLE_POSITION.1))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child(crate::APP_NAME),
            )
            // The version (`aboutVersionLink`, raised by 3 px): the releases.
            .child(
                div()
                    .pl(px(ROW_PADDING))
                    .mt(px(-3.))
                    .child(self.linked_label(
                        "about-version",
                        vec![Part::Link(version, LinkTarget::Plain(repo_url("releases")))],
                        None,
                        13.,
                        None,
                        FontWeight::NORMAL,
                        (p.window_sub_text_fg, p.window_sub_text_fg),
                        cx,
                    )),
            )
            .child(div().h(px(ABOUT_TOP_SKIP)))
            .child(label(
                self,
                "about-1",
                vec![
                    Part::Text("Unofficial free messaging app based on "),
                    Part::Link(
                        "Telegram API".into(),
                        LinkTarget::Url("https://core.telegram.org/api".into()),
                    ),
                    Part::Text(
                        ", a port of Telegram Desktop to Rust. It is not affiliated with Telegram.",
                    ),
                ],
                cx,
            ))
            .child(label(
                self,
                "about-2",
                vec![
                    Part::Text("This software is licensed under "),
                    Part::Link(
                        "GNU GPL".into(),
                        LinkTarget::Url(repo_url("blob/main/LICENSE")),
                    ),
                    Part::Text(" version 3. Source code is available on "),
                    Part::Link("GitHub".into(), LinkTarget::Url(repo_url(""))),
                    Part::Text("."),
                ],
                cx,
            ))
            // The room the picture was made for.
            .child(div().h(px(shown * (ABOUT_LINE + ABOUT_SKIP))));
        let close = self.box_button("about-close", "Close", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        // Under the picture "Close" stands at the left; it changes its side
        // half way.
        let close = close.opacity((2. * shown - 1.).abs());
        self.box_frame_aligned(width, body, vec![close], shown >= 0.5)
            .relative()
            .child(div().h(gpui::px(lg(super::kira::BOX_EXTRA_BOTTOM) * shown)))
            .when(shown > 0., |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(px(BOX_RADIUS))
                        .overflow_hidden()
                        .opacity(shown)
                        .children(self.render_kira(lg(width), window, cx)),
                )
            })
            .into_any_element()
    }

    /// How much the About box's picture shows: it fades (200 ms) when the
    /// window gets or loses the room for it.
    fn about_picture_shown(&self, room: bool, window: &Window) -> f32 {
        let state = &self.layers.about_fits;
        let since = match state.get() {
            None => {
                state.set(Some((room, None)));
                None
            }
            Some((was, since)) if was == room => since,
            Some((_, since)) => {
                // Turned back half way: from where it is.
                let done = since.map_or(1., |s| s.elapsed().as_secs_f32() / PICTURE_FADE);
                let left = (1. - done).clamp(0., 1.) * PICTURE_FADE;
                let start =
                    std::time::Instant::now().checked_sub(std::time::Duration::from_secs_f32(left));
                state.set(Some((room, start)));
                start
            }
        };
        let t = since.map_or(1., |s| (s.elapsed().as_secs_f32() / PICTURE_FADE).min(1.));
        if t < 1. {
            window.request_animation_frame();
        }
        if room { t } else { 1. - t }
    }

    /// `HiddenUrlClickHandler::Open`'s box: the address with its domain bold
    /// (or the letters of another alphabet marked).
    fn render_open_link(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let [pl, pt, pr, _] = BOX_PADDING;
        let url = self.layers.open_link.clone().unwrap_or_default();
        let shown = crate::links::shown(&url);
        let me = self.accounts.read(cx).active().and_then(|s| s.me.as_ref());
        let peer = me.map_or(tdr_data::tdr_storage::PeerKey::user(0), |m| m.peer);
        let label = self.link_label(peer, &shown, lg(BOX_WIDTH) - lg(pl) - lg(pr), window, cx);
        let body = div()
            .flex()
            .flex_col()
            .pt(px(BOX_MARGIN_TOP + pt))
            .pl(px(pl))
            .pr(px(pr))
            .text_size(font.size)
            .line_height(px(BOX_LABEL_LINE))
            .text_color(c(p.box_text_fg))
            .child("Open this link?")
            .child(div().h(px(BOX_LABEL_LINE)))
            .child(label)
            .when(shown.suspicious, |d| {
                d.child(div().h(px(BOX_LABEL_LINE))).child(
                    "Highlighted characters are from a different alphabet than the rest of \
                     the address.",
                )
            });
        let confirm = self.box_button(
            "open-link-confirm",
            "Open",
            false,
            window,
            cx,
            move |this, window, cx| {
                this.layers.hide_layer();
                this.open_url(&url, window, cx);
            },
        );
        let cancel = self.box_button(
            "open-link-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        self.box_frame(BOX_WIDTH, body, vec![confirm, cancel])
            .into_any_element()
    }

    /// `Window::Controller::showLogoutConfirmation`: a `ConfirmBox`.
    fn render_logout(&self, account: u32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let [pl, pt, pr, pb] = BOX_PADDING;
        let body = div()
            .pt(px(BOX_MARGIN_TOP + pt))
            .pl(px(pl))
            .pr(px(pr))
            .pb(px(pb))
            .text_size(font.size)
            .line_height(px(BOX_LABEL_LINE))
            .text_color(c(p.box_text_fg))
            .child("Are you sure you want to log out?");
        let confirm = self.box_button(
            "logout-confirm",
            "Log out",
            true,
            window,
            cx,
            move |this, _, cx| {
                this.layers.hide_all();
                this.accounts.update(cx, |a, cx| a.log_out(account, cx));
            },
        );
        let cancel = self.box_button(
            "logout-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| {
                this.layers.hide_layer();
            },
        );
        self.box_frame(BOX_WIDTH, body, vec![confirm, cancel])
            .into_any_element()
    }

    /// `MakeConfirmBox` of the emoji panel's "Reset recents".
    fn render_reset_recent_emoji(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let [pl, pt, pr, pb] = BOX_PADDING;
        let body = div()
            .pt(px(BOX_MARGIN_TOP + pt))
            .pl(px(pl))
            .pr(px(pr))
            .pb(px(pb))
            .text_size(font.size)
            .line_height(px(BOX_LABEL_LINE))
            .text_color(c(p.box_text_fg))
            .child("Do you want to reset recent emoji?");
        let confirm = self.box_button(
            "emoji-reset-confirm",
            "Reset",
            true,
            window,
            cx,
            |this, _, _| {
                this.layers.hide_layer();
                this.emoji_reset_recent();
            },
        );
        let cancel = self.box_button(
            "emoji-reset-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| {
                this.layers.hide_layer();
            },
        );
        self.box_frame(BOX_WIDTH, body, vec![confirm, cancel])
            .into_any_element()
    }

    /// `VoiceRecordBar::showDiscardBox`: a `ConfirmBox` with "Discard" in red.
    fn render_discard_recording(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let [pl, pt, pr, pb] = BOX_PADDING;
        let text = self.record_discard_text();
        let body = div()
            .pt(px(BOX_MARGIN_TOP + pt))
            .pl(px(pl))
            .pr(px(pr))
            .pb(px(pb))
            .text_size(font.size)
            .line_height(px(BOX_LABEL_LINE))
            .text_color(c(p.box_text_fg))
            .child(text);
        let confirm = self.box_button(
            "record-discard-confirm",
            "Discard",
            true,
            window,
            cx,
            |this, _, cx| {
                this.layers.hide_layer();
                this.record_discard(cx);
            },
        );
        let cancel = self.box_button(
            "record-discard-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| {
                this.layers.hide_layer();
            },
        );
        self.box_frame(BOX_WIDTH, body, vec![confirm, cancel])
            .into_any_element()
    }

    /// `DeleteChatBox` for a group or channel: its userpic and name
    /// (`IconWithTitle`), the question, "Leave" in red and "Cancel". Leaving closes
    /// the chat (`closeChatFromWindows`).
    fn render_leave(
        &self,
        peer: tdr_data::tdr_storage::PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let chat = self.chat_item(peer).cloned();
        let (name, question) = match &chat {
            Some(c) => (
                c.name.clone(),
                if c.kind == tdr_data::describe::PeerKind::Channel {
                    "Are you sure you want to leave\nthis channel?"
                } else {
                    "Are you sure you want to leave this group?"
                },
            ),
            None => (String::new(), "Are you sure you want to leave this group?"),
        };
        let font = scale::font(14.);
        let title_font = scale::font(TITLE_FONT);
        let [pl, pt, pr, pb] = BOX_PADDING;
        let userpic = chat.as_ref().map(|c| self.chat_userpic(LEAVE_USERPIC, c));
        // `AddSkip` twice around the userpic line (`defaultVerticalListSkip`).
        let head = div()
            .flex()
            .items_center()
            .pl(px(pl))
            .pr(px(pr))
            .pt(px(BOX_MARGIN_TOP + 2. * LIST_SKIP))
            .pb(px(2. * LIST_SKIP))
            .children(userpic.map(|u| div().flex_none().child(u)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .pl(px(LEAVE_TITLE_SKIP))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child(crate::one_line::one_line(name)),
            );
        let body = div().flex().flex_col().child(head).child(
            div()
                .pl(px(pl))
                .pr(px(pr))
                .pb(px(LIST_SKIP + pb))
                .text_size(font.size)
                .line_height(px(BOX_LABEL_LINE))
                .text_color(c(p.box_text_fg))
                .children(question.split('\n').map(|l| div().child(l.to_string()))),
        );
        let _ = pt;
        let confirm = self.box_button(
            "leave-confirm",
            "Leave",
            true,
            window,
            cx,
            move |this, window, cx| {
                this.layers.hide_all();
                if this.selected == Some(peer) {
                    this.close_chat(window, cx);
                }
                let _ = this.commands.send(crate::bridge::Command::Leave(peer));
            },
        );
        let cancel = self.box_button("leave-cancel", "Cancel", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(BOX_WIDTH, body, vec![confirm, cancel])
            .into_any_element()
    }

    /// `ConfirmUngroupCommunityChats`: "Show as One Chat" is turned off.
    fn render_ungroup(
        &self,
        peer: tdr_data::tdr_storage::PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let title_font = scale::font(TITLE_FONT);
        let [pl, _, pr, pb] = BOX_PADDING;
        let text = [
            "Chats from this community will appear",
            "separately in your chat list.",
        ];
        let body = div()
            .flex()
            .flex_col()
            .pl(px(pl))
            .pr(px(pr))
            .pt(px(14.))
            .pb(px(pb))
            .child(
                div()
                    .pb(px(12.))
                    .text_size(title_font.size)
                    .line_height(title_font.line_height())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(c(p.box_title_fg))
                    .child("Ungroup Chats"),
            )
            .children(text.map(|line| {
                div()
                    .text_size(font.size)
                    .line_height(px(BOX_LABEL_LINE))
                    .text_color(c(p.box_text_fg))
                    .child(line)
            }));
        let confirm = self.box_button(
            "ungroup-confirm",
            "Ungroup",
            true,
            window,
            cx,
            move |this, _, _| {
                this.layers.hide_layer();
                let command = crate::bridge::Command::CollapseCommunity { peer, on: false };
                let _ = this.commands.send(command);
            },
        );
        let cancel = self.box_button(
            "ungroup-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| {
                this.layers.hide_layer();
            },
        );
        self.box_frame(BOX_WIDTH, body, vec![confirm, cancel])
            .into_any_element()
    }

    /// The layers over the window's body (below the title bar).
    pub(super) fn render_layers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.layers.settle();
        self.ai_layers_settled();
        self.gif_caption_settled(cx);
        if self.layers.animating() {
            window.request_animation_frame();
        }
        let menu_p = self.layers.menu_progress();
        let bg = self.layers.bg_opacity();
        let special = self.layers.special_drawn;
        let layer = self.layers.layer_drawn;
        if menu_p <= 0. && bg <= 0. && special.is_none() && layer.is_none() {
            return None;
        }
        // The wallet's card dims and blurs what is under it by itself.
        let wallet = matches!(layer, Some(LayerBox::WalletCard(_)));
        let bg = if wallet && special.is_none() { 0. } else { bg };
        let p = self.palette();
        let size = window.viewport_size();
        let (w, h) = (
            f32::from(size.width),
            f32::from(size.height) - lg(TITLE_HEIGHT),
        );
        let menu_w = lg(MENU_WIDTH);
        let menu_right = (menu_w * menu_p).round();
        // Boxes showing while the menu hides move right by half its visible part.
        let shift = if self.layers.a_menu.is_some_and(|a| a.animating()) {
            (menu_right / 2.).round()
        } else {
            0.
        };
        let special_op = self.layers.special_opacity();
        let layer_op = if wallet {
            1.
        } else {
            self.layers.layer_opacity()
        };
        // In a narrow window Settings is a section over the content, not a layer
        // (`Info::LayerWidget::parentResized` moves it into one): no dim under it.
        let section = matches!(
            special,
            Some(Special::Settings | Special::Downloads | Special::Profile)
        ) && w < lg(INFO_MINIMAL_WIDTH);
        let bg = if section && layer.is_none() {
            bg * (1. - special_op)
        } else {
            bg
        };

        // Below the title bar, over the whole window body.
        let mut root = div()
            .absolute()
            .top(gpui::px(lg(TITLE_HEIGHT)))
            .left_0()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .overflow_hidden()
            .child(
                div()
                    .id("layer-dim")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(gpui::px(menu_right))
                    .w(gpui::px(w - menu_right))
                    .bg(c(p.layer_bg))
                    .opacity(bg)
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            // `backgroundClicked`.
                            this.layers.hide_current();
                            cx.notify();
                        }),
                    ),
            );
        if menu_right > 0. {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(menu_right - menu_w))
                    .w(gpui::px(menu_w))
                    .h_full()
                    .shadow(box_shadow())
                    .child(self.render_main_menu(window, cx)),
            );
        }
        if section {
            // `Window::SlideAnimation`: the section comes from the right over the
            // darkening content, its shadow on its left edge.
            let left = self.filters_width();
            let width = w - left;
            let progress = anim::ease_out_circ(special_op);
            let coord = width * (1. - progress);
            let over = layer.map(|_| layer_op).unwrap_or(0.);
            root = root
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(gpui::px(left))
                        .w(gpui::px(coord))
                        .h_full()
                        .bg(c(p.slide_fade_out_bg))
                        .opacity(progress),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(gpui::px(left + coord))
                        .w(gpui::px(width))
                        .h_full()
                        .child(match special {
                            Some(Special::Downloads) => {
                                self.render_downloads(true, width, h, window, cx)
                            }
                            Some(Special::Profile) => {
                                self.render_info_layer(true, width, h, window, cx)
                            }
                            _ => self.render_settings_section(left, width, window, cx),
                        })
                        .when(over > 0., |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left_0()
                                    .right_0()
                                    .bg(c(p.layer_bg))
                                    .opacity(over),
                            )
                        }),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(gpui::px(
                            left + coord - crate::icons::icon_width(Icon::SlideShadow, window),
                        ))
                        .h_full()
                        .opacity(progress)
                        .child(crate::icons::stretched(
                            Icon::SlideShadow,
                            p.slide_fade_out_shadow_fg,
                            window,
                        )),
                );
        } else if let Some(special) = special {
            let (left, top, width, max_h) = Self::settings_geometry(w, h);
            let over = layer
                .filter(|_| !wallet)
                .map(|_| layer_op * special_op)
                .unwrap_or(0.);
            root = root.child(
                div()
                    .absolute()
                    .left(gpui::px(left + shift))
                    .top(gpui::px(top))
                    .w(gpui::px(width))
                    .opacity(special_op)
                    .child(match special {
                        Special::Settings => self.render_settings(width, max_h, window, cx),
                        Special::IntroSettings => {
                            self.render_intro_settings(width, max_h, window, cx)
                        }
                        Special::Downloads => {
                            self.render_downloads(false, width, max_h, window, cx)
                        }
                        Special::Profile => self.render_info_layer(false, width, max_h, window, cx),
                    })
                    .when(over > 0., |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .rounded(px(BOX_RADIUS))
                                .bg(c(p.layer_bg))
                                .opacity(over),
                        )
                    }),
            );
        }
        if self.layers.layer.is_some() {
            // What is under the box takes no clicks, wheel or hover: a click beside it
            // closes it.
            root = root.child(
                div()
                    .id("layer-under-box")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.layers.hide_layer();
                            cx.notify();
                        }),
                    ),
            );
        }
        if let Some(b) = layer {
            let content = match b {
                LayerBox::About => self.render_about(window, cx),
                LayerBox::InfoBlock => self.render_info_question(true, window, cx),
                LayerBox::InfoDeleteContact => self.render_info_question(false, window, cx),
                LayerBox::Gift => self.render_gift_box(window, cx),
                LayerBox::Status => self.render_status_box(window, cx),
                LayerBox::GiftedStars => self.render_gifted_stars(window, cx),
                LayerBox::Bought => self.render_bought(window, cx),
                LayerBox::StarEntry => self.render_star_entry(window, cx),
                LayerBox::StarSubscription => self.render_star_subscription(window, cx),
                LayerBox::StarPackages => self.render_star_packages(window, cx),
                LayerBox::StarFriends => self.render_star_friends(window, cx),
                LayerBox::StarRefJoin => self.render_star_ref_join(window, cx),
                LayerBox::StarRefLink => self.render_star_ref_link(window, cx),
                LayerBox::StarRefRevoke => self.render_star_ref_revoke(window, cx),
                LayerBox::Rating(peer) => self.render_rating_box(peer, window, cx),
                LayerBox::WalletCard(peer) => self.render_wallet_card(peer, window, cx),
                LayerBox::PollOption => self.render_poll_option(window, cx),
                LayerBox::StopPoll => self.render_stop_poll(window, cx),
                LayerBox::Giveaway => self.render_giveaway(window, cx),
                LayerBox::Qr(peer) => self.render_qr_box(peer, window, cx),
                LayerBox::GiftValue => self.render_gift_value(window, cx),
                LayerBox::GiftTraits => self.render_gift_traits(window, cx),
                LayerBox::ShortInfo => self.render_short_info(window, cx),
                LayerBox::OpenLink => self.render_open_link(window, cx),
                LayerBox::Community(peer) => self.render_community_box(peer, window, cx),
                LayerBox::Ungroup(peer) => self.render_ungroup(peer, window, cx),
                LayerBox::CommunityJoin => self.render_community_join(window, cx),
                LayerBox::LogOut(id) => self.render_logout(id, window, cx),
                LayerBox::Leave(peer) => self.render_leave(peer, window, cx),
                LayerBox::ResetRecentEmoji => self.render_reset_recent_emoji(window, cx),
                LayerBox::DiscardRecording => self.render_discard_recording(window, cx),
                LayerBox::Countries => self.render_country_box(window, cx),
                LayerBox::EmojiSet => self.render_emoji_set_box(window, cx),
                LayerBox::GifCaption => self.render_gif_caption(window, cx),
                LayerBox::RemoveEmojiSet => self.render_remove_emoji_set(window, cx),
                LayerBox::SendAs(peer) => self.render_send_as_box(peer, window, cx),
                LayerBox::Transcription => self.render_transcription_box(window, cx),
                LayerBox::ChooseDevice(kind) => self.render_device_box(kind, window, cx),
                LayerBox::DictationInfo => self.render_dictation_info(window, cx),
                LayerBox::DeleteSpeechModels => self.render_delete_speech_models(window, cx),
                LayerBox::AiCompose => self.render_ai_editor(window, cx),
                LayerBox::AiLanguage => self.render_ai_language(window, cx),
                LayerBox::AiNewStyle => self.render_ai_new_style(window, cx),
                LayerBox::AiToneIcon => self.render_ai_tone_icon(window, cx),
                LayerBox::Cocoon => self.render_cocoon(window, cx),
                LayerBox::AiDeleteTone => self.render_ai_delete_tone(window, cx),
                LayerBox::AiHotkey => self.render_ai_hotkey(window, cx),
                LayerBox::AiPreviewTone => self.render_ai_preview_tone(window, cx),
                LayerBox::DeleteMessages => self.render_delete_box(window, cx),
                LayerBox::Forward => self.render_forward_box(window, cx),
                LayerBox::Share => self.render_share_box(window, cx),
                LayerBox::SearchFrom => self.render_from_box(window, cx),
                LayerBox::Calendar => self.render_calendar(window, cx),
                LayerBox::CalendarMonth => self.render_calendar_month(window, cx),
                LayerBox::CalendarClear => self.render_calendar_clear(window, cx),
                LayerBox::ForwardOptions => self.render_forward_options(window, cx),
                LayerBox::CancelEdit => self.render_cancel_edit(window, cx),
                LayerBox::DeleteDownloads => self.render_delete_downloads(window, cx),
                LayerBox::ClearRecent => self.render_search_question(false, window, cx),
                LayerBox::DisableTop => self.render_search_question(true, window, cx),
                LayerBox::LaunchFile => self.render_launch_file(window, cx),
                LayerBox::Pin { peer, id, unpin } => {
                    self.render_pin_box(peer, id, unpin, window, cx)
                }
            };
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(shift))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(layer_op)
                    .child(content),
            );
        }
        Some(root.into_any_element())
    }

    /// `Info::LayerWidget::countGeometry`: left, top, width and the most height.
    pub(super) fn settings_geometry(w: f32, h: f32) -> (f32, f32, f32, f32) {
        let width = (w - 2. * lg(48.)).min(lg(392.)).max(lg(200.)).floor();
        let left = ((w - width) / 2.).floor();
        let top = (h / 24.).floor().clamp(lg(20.), lg(40.));
        let max_h = (h - 2. * top).max(lg(100.));
        (left, top, width, max_h)
    }
}
