# Profiles and Saved Messages

`ui/info/`, `bridge/profile.rs`.

- Profiles: `tdr_data::profile` (parsing, counts, members), `bridge/profile.rs` (`Command::Profile`,
  `Update::Profile`), `ui/info.rs` (`InfoUi`: a stack of `InfoPage` in the layer and in the third
  column, `Place`), `ui/info/header.rs` (the folding cover), `body.rs` (details, media, actions),
  `people.rs` (members, chats). A click on a name goes through `MainView::show_peer`
  (`PeerClickHandler`'s rules), "View profile" through `show_peer_info`. Tell people from chats by
  `item.kind`, not by the key: the demo's groups have user keys.
- Media lists of a profile: sections and grids are pure functions in `ui/media_list/sections.rs`;
  the polls page is real bubbles (`ui/info/polls.rs`, `render_message_wide`), the "⋮" menus of pages
  are `ListAct`, a list opened at a day loads both ways (`MediaPage`).
- Profiles are read and asked for by their own thread (`bridge/profile/reader.rs`, `takes` says which
  requests), beside the data loop; the server's shared-media counters are wrong for polls, their
  count comes from a search. Placeholders: `ui/info/skeleton.rs`. Bought numbers and usernames,
  the wallet and the rating: `ui/info/nft.rs`, `wallet.rs`, `rating.rs`, `pills.rs`; QR code: `qr.rs`; songs: `music.rs`.
- QR code box: `ui/info/qr.rs` (layers drawn by the CPU, everything in device pixels: the scale is
  `scale::get()`, never `lg(1.)`, which is rounded to a whole pixel), `qr/colors.rs`, `qr/field.rs`; the
  theme is `Profile.share_theme`. Demo: Alice has a gift theme, Daniel an emoji one.
- GRAM card: `ui/info/wallet.rs` (`WalletFx`: the blurred window behind, the clock), `wallet/card.rs`
  (the card as one picture), `wallet/motion.rs` (out of the balance's pill and back). It is a layer that
  dims by itself (`Layers::wallet_drawn`). Its pictures: the test `a_card_is_drawn` (`WALLET_PNG=<dir>`).
- "Saved messages" of a profile open as a thread of Saved Messages (`ThreadKind::Saved`,
  `open_saved_from`). "My Account" in Settings is `InfoPage::Mine`. Texts with links in profile boxes are
  `ui/info/words.rs`.
- A page of the info box with real bubbles draws them on a `PaneRef` with `page`; info toasts with an icon
  are `Toast::info`.
- Saved Messages by chats: `tdr_data::saved::sublists`, the window `InfoPage::Saved` (`saved_body`,
  rows are `RowUse::Sublist`), "My Notes" is our own key, "Author Hidden" is `HIDDEN_AUTHOR_ID` (nobody's
  profile: its title shows a toast). `is_saved_root` tells such a thread from real ones: its messages keep
  "Go to original". `tdr probe saved-chats` counts them.
- Replies have no profile: their info is "Shared media" (`shared_media_page`), whose list begins
  `above_media` under the page's top; subtract it wherever a media list meets the page's scroll.
