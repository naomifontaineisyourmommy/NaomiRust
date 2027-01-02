//! The data side of the app: a background thread with its own async runtime that owns
//! the network client and the cache. The UI thread never waits for the network or the
//! disk; it sends [`Command`]s and receives ready-to-draw [`Update`]s.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::RenderImage;
use tdr_data::describe::{self, PeerKind as ChatKind};
use tdr_data::tdr_storage::FileCache;

use crate::file_cache::Files;

use chrono::Local;
use tdr_api::{Client, Config, SessionData};
use tdr_data::chat_actions::ChatAction;
use tdr_data::filters::{self, ChatFilter, ChatTraits, FilterEntry, FilterIcon};
use tdr_data::tdr_storage::{DialogView, MessageRow, PeerKey, PeerKind, Storage};
use tdr_data::{Applied, Sync};
use tokio::sync::mpsc;
use tracing::{debug, error, info};

pub mod about;
mod account;
pub mod card;
mod command;
pub mod community;
mod data_loop;
mod demo;
mod demo_cards;
mod dialogs;
mod echo;
mod files;
mod folders;
mod forums;
pub mod gift_message;
pub mod gifts;
mod history;
pub mod media_view;
mod messages;
mod online;
pub mod player;
pub mod polls;
mod previews;
pub mod profile;
mod reactions;
mod replies;
pub mod search;
mod send_as;
pub mod send_files;
pub mod service_message;
pub mod stars;
pub mod stickers;
pub mod stories;
mod text;
mod transcription;
mod update;

pub use account::*;
pub use command::*;
pub use data_loop::*;
pub use demo::*;
pub use dialogs::*;
pub use echo::*;
pub use files::*;
pub use folders::*;
pub use forums::*;
pub use history::*;
pub use messages::*;
use online::*;
pub use previews::*;
pub use reactions::*;
use replies::*;
pub use send_as::*;
pub use text::*;
pub use transcription::*;
pub use update::*;

use crate::present;
use crate::rich_text::{Kind as TextKind, TextEntity};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_like_tdesktop() {
        assert_eq!(initials("Pavel Durov"), "PD");
        assert_eq!(initials("telegram"), "T");
        assert_eq!(initials("  "), "");
        assert_eq!(initials("Анна Иванова"), "АИ");
    }
}
