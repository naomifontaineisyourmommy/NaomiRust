# Window, layers, menus, settings

`ui/window.rs`, `ui/layers.rs`, `ui/chrome.rs`, `ui/menus.rs`, `ui/settings.rs`, `ui/focus.rs`, `root.rs`.

- Window controls (folder column, chat search field, "Connecting..." box, chat header
  and message field buttons) live in `ui/chrome.rs`; folders come from
  `tdr_data::filters` (rules and icons ported) through `bridge` (`Update::Folders`,
  `Command::SelectFolder`). Demo flags: `--folders`, `--connecting`.
  `tdr probe folders` prints folder rule sizes and counts (no titles).
- Accounts: `accounts.rs` (registry `data/accounts.txt`, account 1 in `data/`, others in
  `data/accounts/<id>/`; `Accounts` runs a bridge per account and routes updates),
  `root.rs` (the window root, rebuilds `MainView` on switch), `intro.rs` (login screens,
  driven by `tdr_data::login::run`), `ui/main_menu.rs`. Demo: `--accounts` (three fake
  accounts), `--intro` (the login screens; the demo walks through code and password).
  `tdr probe login` checks the login flow (event kinds only).
- Layers (`ui/layers.rs`, tdesktop's `LayerStackWidget`): the main menu, Settings
  (`ui/settings.rs`, the special layer) and boxes (About, the logout confirmation)
  with the stack's animations; they are drawn at the view's root, below the title
  bar. Animation helpers: `anim.rs` (`Simple`, easings). Demo: `--start` (the first
  launch's start screen), `--intro` (the login of "Add Account").
- Countries and phone numbers: `tdr_data::countries` (tdesktop's built-in list in
  `countries_fallback.rs`, generated from `countries_instance.cpp`; `by_code` keeps
  the last country of a shared code like `QHash`). The login's country list and
  settings are layers of `MainView` (`ui/country_box.rs`, `render_intro_settings`),
  asked for through `IntroEvent`.
- Adaptive layout (`Window::Adaptive`): `MainView::one_column` (body under 640 px
  without the folder column), `filters_vertical` (window from 452 px, else folder
  tabs `render_folder_tabs`), `column_slide` (list <-> chat in one column);
  Settings is a section in one column (`render_settings_section`). The window's
  width at the last frame is `window_w`. Demo checks resize the window with
  `MoveWindow` (the `size` step of `scripts/demo.ps1`).
- Links to the repository come only from `REPO_URL` (`main.rs`, from Cargo.toml's
  `repository`) through `ui::layers::repo_url`.
- One running copy per data folder (`instance`, a named pipe); `--demo` is exempt.
- Menus: `popup_menu` draws `Ui::PopupMenu` (geometry, unroll animation, ripple)
  for any area; `ui/menus.rs` builds the chat's menus, `tray_menu` shows the same
  menu in a frameless transparent popup window. Its colors are `defaultMenu`'s
  window colors, not `menuBg*` (the night theme's `menuBgOver` is white).
  `--demo --tray-menu` opens the tray menu for screenshots. The popup window is
  `Opaque`: GPUI's `Transparent` adds a tinted Windows backdrop (the frame is cleared
  to transparent either way).
- Focus: `root.rs` gives the focus back to `MainView` when the focused element goes
  away (`on_focus_lost`), so window-wide actions (Esc) always reach the view.
- About box: `ui/kira.rs` (picture and draggable apple); demo `--about` opens it.
- The product is "NaomiRust Desktop" (`APP_NAME`, exe `naomirust-desktop`); icons in
  `assets/icons` are made from `app-icon.png` (the author's logo), the tray icon is
  the tdesktop plane in the apple's red (`tray.rs`).
- About's apple (`ui/kira.rs`): cut by an alpha flood fill, held by its stem's tip
  (`STEM_TIP`), a pendulum while held; turned images cached per degree.
- The three switches of 12-29 in `app_settings`: `menu_skips_muted`,
  `open_links_silently` (both off), `show_download_sizes` (on; off is tdesktop's look).
- Our own settings: `app_settings.rs` (`data/naomirust.txt`, demo `naomirust-demo.txt`),
  shown under "NaomiRust Settings" (`Page::Naomi`, `naomi_content`, each row
  with a tooltip `SettingTip`). Settings pages are a stack (`Layers::pages`,
  `layers::Page`: Main, Naomi, Calls, Premium), opened by `open_settings_page`
  and sliding in `settings_pages`. Demo: `--settings` /
  `--settings=naomi|calls|premium` open Settings / that page. The drafts fix is
  switched through `tdr_data::KEEP_LOCAL_DRAFTS` (off by default).
- The glow around voice messages being transcribed is off by default
  (`app_settings::transcript_glow`, "Glow while transcribing" in NaomiRust Settings).
- "News" in the main menu is a stub for Premium accounts (`RowAction::News`), hidden by
  `app_settings::hide_news`. The second demo account (`--accounts`) has Premium.
- Focus as in tdesktop: `ui/focus.rs` (`setInnerFocus`: the field has the caret whenever
  nothing else needs it; `keep_focus_layer` keeps it on clicks; `StrayInput` gives typed
  text to the field, `stray_key` Up / PageUp / arrows to the chat). Carets are hidden under menus and in an
  inactive window (`text_input::hide_carets`).
- A click on a date opens the calendar (`ui/dates.rs`), the middle button autoscrolls
  (`ui/autoscroll.rs`), Ctrl+Tab is `ui/chat_switch.rs` (needs two chats opened in the
  session; Ctrl going up reaches it through the root's `on_modifiers_changed`), a right
  click beside a bubble goes to its row (`selection.rs`, `row_at`).
- Interface scale (`ui/interface_scale.rs`, `app_settings::interface_scale`, 0 is the display's):
  it is the window's scale factor (GPUI patch 12, `gpui::set_interface_scale`), so nothing in the
  UI may assume 1.25 or ask the display for its scale. A new scale is taken without a restart:
  cache measured sizes with the scale in their key, or reset them in `MainView::scale_changed`.
  Demo: `--scale=N` (percent). Chats without bubbles ("Plain") will not be ported.
