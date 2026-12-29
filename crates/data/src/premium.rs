//! What Telegram Premium costs (`Api::Premium::reloadPromo`): the options of
//! `help.getPremiumPromo` with their discounts, and the bot that sells it.
//! Nothing here buys anything: the bot's chat does, by hand.

use tdr_api::Client;
use tdr_storage::PeerKey;
use tdr_tl::{enums, functions, types};

use crate::{Applied, Result, Sync, convert, tdr_crypto_random};

/// `Data::PremiumSubscriptionOption`, with amounts instead of texts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeriodOption {
    pub months: i32,
    pub currency: String,
    /// In the currency's smallest units, for the whole period.
    pub amount: i64,
    /// `discount`: percent, 0 without one.
    pub discount: i32,
    /// `costPerMonth`, `costNoDiscount` (with a discount), `costPerYear`.
    pub per_month: i64,
    pub no_discount: Option<i64>,
    pub per_year: i64,
    pub bot_url: String,
}

/// `PremiumSubscriptionOptionsFromTL` over (months, currency, amount, bot url):
/// the discount is counted from the cheapest option of the same currency,
/// normally the monthly one.
pub fn options_of(list: &[(i32, String, i64, String)]) -> Vec<PeriodOption> {
    let monthly = |currency: &str| {
        list.iter()
            .filter(|o| o.1 == currency)
            .min_by_key(|o| o.2)
            .map_or(0., |o| o.2 as f64 / f64::from(o.0.max(1)))
    };
    list.iter()
        .map(|(months, currency, amount, bot_url)| {
            let count = f64::from((*months).max(1));
            let paid = *amount as f64;
            let baseline = monthly(currency) * count;
            let discount = if baseline > 0. {
                ((1. - paid / baseline) * 100.).round() as i32
            } else {
                0
            };
            PeriodOption {
                months: *months,
                currency: currency.clone(),
                amount: *amount,
                discount: discount.max(0),
                per_month: (paid / count).round() as i64,
                no_discount: (discount > 0).then_some(baseline.round() as i64),
                per_year: (paid / (count / 12.)).round() as i64,
                bot_url: bot_url.clone(),
            }
        })
        .collect()
}

/// `help.getPremiumPromo`'s options.
pub async fn options(client: &Client) -> Result<Vec<PeriodOption>> {
    let enums::help::PremiumPromo::PremiumPromo(promo) =
        client.invoke(&functions::help::GetPremiumPromo {}).await?;
    let list: Vec<_> = promo
        .period_options
        .into_iter()
        .map(|o| {
            let enums::PremiumSubscriptionOption::PremiumSubscriptionOption(o) = o;
            (o.months, o.currency, o.amount, o.bot_url)
        })
        .collect();
    Ok(options_of(&list))
}

/// The app config's `premium_bot_username` (`StartPremiumPayment`).
pub async fn bot_username(client: &Client) -> Result<Option<String>> {
    let config = client
        .invoke(&functions::help::GetAppConfig { hash: 0 })
        .await?;
    let enums::help::AppConfig::AppConfig(config) = config else {
        return Ok(None);
    };
    let enums::JSONValue::JsonObject(object) = &config.config else {
        return Ok(None);
    };
    Ok(object.value.iter().find_map(|entry| {
        let enums::JSONObjectValue::JsonObjectValue(entry) = entry;
        match &entry.value {
            enums::JSONValue::JsonString(s)
                if entry.key == "premium_bot_username" && !s.value.is_empty() =>
            {
                Some(s.value.clone())
            }
            _ => None,
        }
    }))
}

/// The bot and its start parameter in an option's `bot_url`
/// (`https://t.me/<bot>?start=<token>`, `tg://resolve?domain=<bot>&start=<token>`);
/// `None` for other links.
pub fn bot_of_url(url: &str) -> Option<(String, String)> {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let value = |key: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_string())
    };
    let name = if path.eq_ignore_ascii_case("tg://resolve") {
        value("domain")?
    } else {
        let rest = path
            .strip_prefix("https://")
            .or_else(|| path.strip_prefix("http://"))
            .unwrap_or(path);
        let name = rest
            .strip_prefix("t.me/")
            .or_else(|| rest.strip_prefix("telegram.me/"))?;
        name.trim_end_matches('/').to_string()
    };
    let valid = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    valid.then(|| (name, value("start").unwrap_or_default()))
}

impl Sync {
    /// `ApiWrap::sendBotStart`: "/start" with a parameter goes through
    /// `messages.startBot`, without one it is a text.
    pub async fn start_bot(&mut self, bot: PeerKey, param: &str) -> Result<Applied> {
        if param.is_empty() {
            return self.send_text(bot, "/start", &[], None).await;
        }
        let hash = self.store.access_hash(bot)?;
        let Some(peer) = convert::input_peer(bot, hash) else {
            return Ok(Applied::default());
        };
        let input = enums::InputUser::InputUser(types::InputUser {
            user_id: bot.id,
            access_hash: hash.unwrap_or_default(),
        });
        let updates = self
            .client
            .invoke(&functions::messages::StartBot {
                bot: input,
                peer,
                random_id: i64::from_le_bytes(tdr_crypto_random()),
                start_param: param.to_string(),
            })
            .await?;
        self.feed(updates).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discounts_as_in_tdesktop() {
        let option = |months, amount| (months, "RUB".to_string(), amount, String::new());
        let list = options_of(&[option(24, 299_000), option(12, 199_000), option(1, 29_900)]);
        assert_eq!(list[0].discount, 58);
        assert_eq!(list[0].per_month, 12_458);
        assert_eq!(list[0].no_discount, Some(717_600));
        assert_eq!(list[0].per_year, 149_500);
        assert_eq!(list[1].discount, 45);
        assert_eq!(list[1].per_month, 16_583);
        assert_eq!(list[2].discount, 0);
        assert_eq!(list[2].no_discount, None);
    }

    #[test]
    fn bot_links() {
        let bot = |url| bot_of_url(url);
        let pair = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(
            bot("https://t.me/SomeBot?start=a_1"),
            pair("SomeBot", "a_1")
        );
        assert_eq!(
            bot("tg://resolve?domain=SomeBot&start=x"),
            pair("SomeBot", "x")
        );
        assert_eq!(bot("https://t.me/SomeBot"), pair("SomeBot", ""));
        assert_eq!(bot("https://t.me/$invoice"), None);
        assert_eq!(bot("https://example.com/a"), None);
    }
}
