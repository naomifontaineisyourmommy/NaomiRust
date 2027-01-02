# Gifts, Stars, Premium, invoices

`ui/info/gifts.rs`, `ui/gift_card.rs`, `ui/stars.rs`, `ui/star_ref.rs`, `ui/premium.rs`.

- Telegram Premium (`ui/premium.rs`): the collapsing top bar `premium_cover`, the options
  with prices (`tdr_data::premium`, amounts by `currency.rs`), feature rows that are not
  buttons (the author's decision), the button opens and starts the Premium bot
  (`Command::OpenPremiumBot`; never press it on the real account in checks).
  `tdr probe premium` prints the prices.
  Every offer of Premium calls `MainView::show_premium` (never tdesktop's
  `ShowPremiumPreviewBox`); toasts with a "Telegram Premium" link are
  `show_premium_toast` (`toast::Toast::rich`).
- Invoices: `Plan::Card.status` (a pill over the picture); pictures of bots' servers are
  `FileLoc::Web`. `tdr probe invoices` loads the cached ones (sizes only).
- Gifts: `tdr_data::gifts` (also the posted stories, and the rules of the filter), the page and the
  pinned ones round the userpic `ui/info/gifts.rs`, the boxes `ui/info/gift_box.rs` (`GiftBox`:
  the gift, its value, traits, the short profile of its owner; the last three go back to the gift).
  A gift's pictures are documents given to `know_document`. Nothing is ever bought.
  Demo: Alice (`--open=1`) has gifts and posts, the channel (`--open=4`) one gift.
- Gifts for sale: `gifts::Resale`, prices are `gifts.rs`'s `price_text`; a gift is opened by its slug with
  `ask_gift`. `box_divider_bg` is the gifts page's background, `box_bg` its text at the bottom.
- Messages about gifts: `tdr_data::gift_message` (parsing), `bridge/gift_message.rs` (texts with marked
  names, `GiftCard`), `ui/gift_card.rs` (cards, the box of Stars). Demo: `--gifts --open=1`.
- Telegram Stars: `tdr_data::stars` (`Entry`: every kind of transaction, its title and about),
  `bridge/stars.rs`, `ui/stars.rs` (the page, packages, friends, boxes of transactions), `ui/star_chart.rs`
  (the statistics). Affiliate programs: `tdr_data::star_ref`, `ui/star_ref.rs`, hidden by
  `app_settings::hide_affiliate`. Demo: `--settings=stars`. `tdr probe stars` prints counts only. Never buy
  Stars, join or leave programs, or change subscriptions on the real account in checks.
