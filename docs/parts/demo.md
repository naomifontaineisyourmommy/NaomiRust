# Demo, checks and probes

Running the app with made-up chats, screenshots, `tdr probe`.

- UI checks: run the app with `--demo [--light|--dark] [--open=N]` (fake chats) and
  capture only its window (bring it to front, copy its rect; `PrintWindow` renders the
  custom-frame window wrongly); never screenshot the real mode (the user's chats).
  Synthetic mouse/keyboard input (SendKeys, mouse_event) is allowed for demo checks,
  but before every input action verify that the foreground window belongs to the demo
  process (`GetForegroundWindow` + `GetWindowThreadProcessId`) and abort otherwise:
  `SetForegroundWindow` can silently fail, and the input then lands in the user's own
  window (once it typed into the user's real Telegram client). Maximize the window for
  tests.
- `scripts/demo.ps1` does all this: `powershell -NoProfile -ExecutionPolicy Bypass -File
  scripts/demo.ps1 -DemoArgs '--demo --dark --open=7' -Out <folder> -Steps 'click 620 60;wait
  600;shot a'` (the steps are its `switch`; coordinates are device pixels of a 1300x900 window).
  `$env:EXE` is the exe to run: check a copy, so that a build can replace the original.
- Demo click coordinates are logical: screenshots are device pixels (divide by the
  scale, 1.25 here).
- Demo checks must not run while the user's own window is in front: `shot`
  guards too, a screenshot never captures anything but the demo window.
- `scripts/demo.ps1`'s `click` waits 400 ms after the press; to catch an animation mid-way, use
  `down` and `rel`, which don't wait, and shoot at once.
- `demo.ps1` needs `--demo` in its arguments: without it the exe opens the user's real account
  (it happened once). The script refuses to start then; keep that check in new scripts.
- Live checks against Telegram use the user's session in `data/` (git-ignored):
  `tdr me`, `tdr selftest reconnect|unknown-key|dc N`. Run cargo with
  `--manifest-path` if the shell cannot `cd` into the bracketed folder.
- `tdr probe message-types [seconds]` counts kinds of messages in all chats and which are not drawn
  (names of kinds and counts only). Never send greetings, start bots, toggle checklists or share
  anything on the real account in checks.
- "ABORT: foreground is not the demo" is also what a crashed demo looks like: look at the time and the
  place of the last record of the worktree's `data/crash.log` after every run.
