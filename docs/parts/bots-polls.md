# Bots and polls

`ui/bot_keyboard.rs`, `ui/polls.rs`, `bridge/polls.rs`.

- Bot buttons: `BotButton.color`/`icon` (`keyboardButtonStyle`),
  `bot_keyboard::button_label`. Invoices are `Plan::Card` with `boxed: false`.
- Bot keyboards (`ui/bot_keyboard.rs`) follow `ReplyKeyboard`'s geometry; messages with inline
  buttons have no tail and small bottom corners.
- Polls: `tdr_data::polls`, `bridge/polls.rs` (a poll by its id with all its messages), `ui/polls.rs`
  (`PollPlan`: what is shown and allowed, its layout is shared by the height and the drawing;
  `PollsUi.now` is newer than the messages), the results page `ui/info/poll_results.rs`. Messages of a
  profile's lists (polls, "Saved messages") are `ui/info/polls.rs`. Never vote in real polls in
  checks. Demo: Daniel (`--open=7`) has four polls, a quiz among them.
- `PollPlan.info` is the room of the time at the bubble's corner, set by `render_message` once it is known.
