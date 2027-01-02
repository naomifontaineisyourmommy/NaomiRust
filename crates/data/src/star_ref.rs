//! Affiliate programs of mini apps (`Info::BotStarRef`): what a bot shares with those
//! who bring people to it, the list of programs, and our own links.

use tdr_api::Client;
use tdr_storage::{PeerKey, PeerRow};
use tdr_tl::{enums, functions};

use crate::Result;
use crate::convert::{chat_row, user_row};
use crate::stars::Amount;

const PAGE: i32 = 50;

/// `StarRefProgram`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub bot: PeerKey,
    /// Tenths of a percent.
    pub commission: i32,
    /// 0: forever.
    pub months: i32,
    /// What the bot earns from a person a day, on average.
    pub daily: Option<Amount>,
}

impl Program {
    /// `FormatCommission`.
    pub fn percent(&self) -> String {
        percent(self.commission)
    }

    /// `FormatProgramDuration`.
    pub fn duration(&self) -> String {
        match self.months {
            0 => "Forever".into(),
            m if m < 12 => counted(m, "month"),
            m => counted(m / 12, "year"),
        }
    }

    /// `FormatForProgramDuration`: what stands in bold after "for ".
    pub fn lasts(&self) -> String {
        match self.months {
            0 => "lifetime".into(),
            _ => self.duration(),
        }
    }
}

pub fn percent(permille: i32) -> String {
    match permille % 10 {
        0 => format!("{}%", permille / 10),
        tenth => format!("{}.{}%", permille / 10, tenth),
    }
}

fn counted(n: i32, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

pub(crate) fn program(p: &enums::StarRefProgram) -> Option<Program> {
    let enums::StarRefProgram::StarRefProgram(p) = p;
    // One that ends has `end_date`; the server stops it by itself.
    (p.commission_permille > 0).then(|| Program {
        bot: PeerKey::user(p.bot_id),
        commission: p.commission_permille,
        months: p.duration_months.unwrap_or(0),
        daily: (p.daily_revenue_per_user.as_ref())
            .map(Amount::of)
            .filter(|a| !a.is_zero()),
    })
}

/// `ConnectedBot`: a program somebody of ours takes part in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joined {
    pub program: Program,
    pub link: String,
    pub date: i32,
    /// How many opened the bot through the link.
    pub users: i64,
    pub revoked: bool,
}

fn joined(answer: &enums::payments::ConnectedStarRefBots) -> (Vec<Joined>, Vec<PeerRow>, i32) {
    let enums::payments::ConnectedStarRefBots::ConnectedStarRefBots(a) = answer;
    let list = (a.connected_bots.iter())
        .map(
            |enums::ConnectedBotStarRef::ConnectedBotStarRef(b)| Joined {
                program: Program {
                    bot: PeerKey::user(b.bot_id),
                    commission: b.commission_permille,
                    months: b.duration_months.unwrap_or(0),
                    daily: None,
                },
                link: b.url.clone(),
                date: b.date,
                users: b.participants,
                revoked: b.revoked,
            },
        )
        .collect();
    let users = a.users.iter().filter_map(user_row).collect();
    (list, users, a.count)
}

/// `SuggestedSort`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    #[default]
    Profitability,
    Revenue,
    Date,
}

#[derive(Debug, Default)]
pub struct Programs {
    pub list: Vec<Program>,
    pub users: Vec<PeerRow>,
    pub next: Option<String>,
}

/// A page of the programs that can be joined (`payments.getSuggestedStarRefBots`).
pub async fn suggested(
    client: &Client,
    peer: enums::InputPeer,
    sort: Sort,
    offset: &str,
) -> Result<Programs> {
    let request = functions::payments::GetSuggestedStarRefBots {
        order_by_revenue: sort == Sort::Revenue,
        order_by_date: sort == Sort::Date,
        peer,
        offset: offset.to_string(),
        limit: PAGE,
    };
    let enums::payments::SuggestedStarRefBots::SuggestedStarRefBots(a) =
        client.invoke(&request).await?;
    Ok(Programs {
        list: a.suggested_bots.iter().filter_map(program).collect(),
        users: a.users.iter().filter_map(user_row).collect(),
        next: a.next_offset.filter(|n| !n.is_empty() && n != offset),
    })
}

/// The programs joined already, without the links taken back.
pub async fn connected(
    client: &Client,
    peer: enums::InputPeer,
) -> Result<(Vec<Joined>, Vec<PeerRow>)> {
    let mut out = (Vec::new(), Vec::new());
    let mut seen = 0;
    let mut after: Option<(i32, String)> = None;
    loop {
        let request = functions::payments::GetConnectedStarRefBots {
            peer: peer.clone(),
            offset_date: after.as_ref().map(|a| a.0),
            offset_link: after.as_ref().map(|a| a.1.clone()),
            limit: PAGE,
        };
        let (list, users, count) = joined(&client.invoke(&request).await?);
        seen += list.len() as i32;
        after = list.last().map(|j| (j.date, j.link.clone()));
        out.0.extend(list.into_iter().filter(|j| !j.revoked));
        out.1.extend(users);
        if after.is_none() || seen >= count {
            return Ok(out);
        }
    }
}

/// Our link for one bot, if there is one.
pub async fn connected_one(
    client: &Client,
    peer: enums::InputPeer,
    bot: enums::InputUser,
) -> Result<Option<Joined>> {
    let request = functions::payments::GetConnectedStarRefBot { peer, bot };
    let (list, _, _) = joined(&client.invoke(&request).await?);
    Ok(list.into_iter().next())
}

/// `ConnectStarRef`: joins a bot's program for a chat of ours.
pub async fn connect(
    client: &Client,
    peer: enums::InputPeer,
    bot: enums::InputUser,
) -> Result<Option<Joined>> {
    let request = functions::payments::ConnectStarRefBot { peer, bot };
    let (list, _, _) = joined(&client.invoke(&request).await?);
    Ok(list.into_iter().next())
}

/// Takes a link back ("Leave").
pub async fn revoke(client: &Client, peer: enums::InputPeer, link: &str) -> Result<()> {
    let request = functions::payments::EditConnectedStarRefBot {
        revoked: true,
        peer,
        link: link.to_string(),
    };
    client.invoke(&request).await?;
    Ok(())
}

/// Who may get the commissions besides us: our channels and bots.
pub async fn recipients(client: &Client) -> Result<Vec<PeerRow>> {
    let channels = functions::channels::GetAdminedPublicChannels {
        by_location: false,
        check_limit: false,
        for_personal: false,
        for_community_peer: false,
    };
    let bots = functions::bots::GetAdminedBots {};
    let (channels, bots) = tokio::join!(client.invoke(&channels), client.invoke(&bots));
    let chats = match channels? {
        enums::messages::Chats::Chats(c) => c.chats,
        enums::messages::Chats::Slice(c) => c.chats,
    };
    let mine = |chat: &&enums::Chat| match chat {
        enums::Chat::Channel(c) => {
            let may = c.admin_rights.as_ref().is_some_and(|r| {
                let enums::ChatAdminRights::ChatAdminRights(r) = r;
                r.post_messages
            });
            c.broadcast && (c.creator || may)
        }
        _ => false,
    };
    let mut out: Vec<PeerRow> = chats.iter().filter(mine).filter_map(chat_row).collect();
    out.extend(bots.unwrap_or_default().iter().filter_map(user_row));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_in_words() {
        let of = |commission, months| Program {
            bot: PeerKey::user(1),
            commission,
            months,
            daily: None,
        };
        assert_eq!(of(800, 12).percent(), "80%");
        assert_eq!(of(805, 12).percent(), "80.5%");
        assert_eq!(of(1, 0).duration(), "Forever");
        assert_eq!(of(1, 0).lasts(), "lifetime");
        assert_eq!(of(1, 1).duration(), "1 month");
        assert_eq!(of(1, 11).lasts(), "11 months");
        assert_eq!(of(1, 36).duration(), "3 years");
    }
}
