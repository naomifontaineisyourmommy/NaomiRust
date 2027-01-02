//! Our online status.

use super::*;

/// How long the user may be away (no input) and still count as online
/// (`ServerConfig::offlineIdleTimeout`), and how often an online client says
/// so again (`onlineUpdatePeriod`).
pub(super) const OFFLINE_IDLE: Duration = Duration::from_millis(30_000);

pub(super) const ONLINE_PERIOD: Duration = Duration::from_millis(120_000);

/// The time since the last keyboard or mouse input anywhere
/// (`Core::App().lastNonIdleTime()`, `base::Platform::LastUserInputTime`).
pub(super) fn idle_time() -> Duration {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::SystemInformation::GetTickCount;
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut info).as_bool() {
            return Duration::from_millis(GetTickCount().wrapping_sub(info.dwTime) as u64);
        }
    }
    Duration::ZERO
}

/// `Updates::updateOnline`'s state.
pub(super) struct Online {
    pub(super) window_active: bool,
    /// What the server was told last (`_lastWasOnline`), and when.
    pub(super) sent: Option<bool>,
    pub(super) set_at: Instant,
    /// When to look again.
    pub(super) check_at: tokio::time::Instant,
}

impl Online {
    pub(super) fn new() -> Self {
        Self {
            window_active: false,
            sent: None,
            set_at: Instant::now(),
            check_at: tokio::time::Instant::now(),
        }
    }

    /// Sends the status if it changed or is due again; plans the next look.
    pub(super) async fn update(&mut self, sync: &mut Sync, other_offline: bool) {
        let idle = idle_time();
        let online = self.window_active && idle < OFFLINE_IDLE;
        let now = Instant::now();
        let due = self.set_at + ONLINE_PERIOD <= now;
        if self.sent != Some(online) || (online && (due || other_offline)) {
            match sync.update_status(!online).await {
                Ok(()) => {
                    self.sent = Some(online);
                    self.set_at = now;
                }
                Err(e) => error!("online: {e}"),
            }
        }
        let next = if online {
            (ONLINE_PERIOD.saturating_sub(self.set_at.elapsed())).min(OFFLINE_IDLE - idle)
        } else if self.window_active {
            // Away: back as soon as there is input (`checkIdleFinish`).
            Duration::from_millis(900)
        } else {
            ONLINE_PERIOD
        };
        self.check_at = tokio::time::Instant::now() + next.max(Duration::from_millis(100));
    }
}

/// "26 members, 3 online" (`lng_chat_status_members_online`) when someone besides
/// us is online.
pub(super) async fn send_online(
    sync: &mut Sync,
    peer: PeerKey,
    members: i32,
    tx: &mpsc::UnboundedSender<Update>,
) {
    match sync.online_members(peer, members).await {
        Ok(Some((members, online, only_me))) if online > 0 && !only_me => {
            let text = format!(
                "{}, {online} online",
                present::count_text(members, "member", "members")
            );
            let _ = tx.send(Update::Members { peer, text });
        }
        Ok(_) => {}
        Err(e) => error!("online: {e}"),
    }
}
