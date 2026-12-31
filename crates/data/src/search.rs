//! Search, as tdesktop does it: chats are matched by their names here
//! (`PeerData::fillNames`, `IndexedList::filtered`), people, channels and
//! bots are asked for with `contacts.search`, messages with
//! `messages.searchGlobal`.

use tdr_api::Client;
use tdr_storage::{MessageRow, PeerKey, PeerRow};
use tdr_tl::{enums, functions, types};

use crate::describe::ReactionKey;
use crate::{Result, Sync, convert};

/// `kSearchPerPage`.
pub const PER_PAGE: i32 = 50;
/// `kSharedMediaLimit`: the first page's size is the server's own.
const MEDIA_PER_PAGE: i32 = 100;
/// `SearchPeopleLimit`.
const PEOPLE_LIMIT: i32 = 5;
/// `kTypedLimit`: with only channels or only bots asked for.
const TYPED_LIMIT: i32 = 50;
/// `Data::TopPeers`' `kLimit`.
const TOP_PEERS_LIMIT: i32 = 64;

// ----- Words -----

/// `RemoveOneAccent`: a letter and what is folded into it.
const ACCENTS: &[(char, &str)] = &[
    (
        'a',
        "ẚÁáÀàĂăẮắẰằẴẵẲẳÂâẤấẦầẪẫẨẩǍǎÅåǺǻÄäǞǟÃãȦȧǠǡĄąĀāẢảȀȁȂȃẠạẶặẬậḀḁȺⱥǼǽǢǣĹａ",
    ),
    ('b', "ḂḃḄḅḆḇɃƀᵬƁɓƂƃｂ"),
    ('c', "ĆćĈĉČčĊċÇçḈḉȻȼƇƈɕｃ"),
    ('d', "ĎďḊḋḐḑḌḍḒḓḎḏĐđᵭƉɖƊɗƋƌȡðｄ"),
    (
        'e',
        "ÉƏƎǝéÈèĔĕÊêẾếỀềỄễỂểĚěËëẼẽĖėȨȩḜḝĘęĒēḖḗḔḕẺẻȄȅȆȇẸẹỆệḘḙḚḛɆɇɚɝｅ",
    ),
    ('f', "ḞḟᵮƑƒｆ"),
    ('g', "ǴǵĞğĜĝǦǧĠġĢģḠḡǤǥƓɠｇ"),
    ('h', "ĤĥȞȟḦḧḢḣḨḩḤḥḪḫ̱ẖĦħⱧⱨｈ"),
    ('i', "ÍíÌìĬĭÎîǏǐÏïḮḯĨĩİĮįĪīỈỉȈȉȊȋỊịḬḭıƗɨｉ"),
    ('j', "Ĵĵ̌ǰȷɈɉʝɟʄｊ"),
    ('k', "ḰḱǨǩĶķḲḳḴḵƘƙⱩⱪｋ"),
    ('l', "ĺĽľĻļḶḷḸḹḼḽḺḻŁł̣ĿŀȽƚⱠⱡⱢɫɬɭȴｌ"),
    ('m', "ḾḿṀṁṂṃɱｍ"),
    ('n', "ŃńǸǹŇňÑñṄṅŅņṆṇṊṋṈṉƝɲȠƞɳȵｎ"),
    ('t', "̈ÞþŤťẗṪṫŢţṬṭȚțṰṱṮṯŦŧȾⱦᵵƫƬƭƮʈȶｔ"),
    (
        'o',
        "ÓóÒòŎŏÔôỐốỒồỖỗỔổǑǒÖöȪȫŐőÕõṌṍṎṏȬȭȮȯȰȱØøǾǿǪǫǬǭŌōṒṓṐṑỎỏȌȍȎȏƠơỚớỜờỠỡỞởỢợỌọỘộƟɵｏ",
    ),
    ('p', "ṔṕṖṗⱣƤƥ̃ｐ"),
    ('q', "ʠɊɋｑ"),
    ('r', "ŔŕŘřṘṙŖŗȐȑȒȓṚṛṜṝṞṟɌɍᵲɼⱤɽɾᵳｒ"),
    ('s', "ßŚśṤṥŜŝŠšṦṧṠṡẛŞşṢṣṨṩȘșʂ̩ｓ"),
    (
        'u',
        "ÚúÙùŬŭÛûǓǔŮůÜüǗǘǛǜǙǚǕǖŰűŨũṸṹŲųŪūṺṻỦủȔȕȖȗƯưỨứỪừỮữỬửỰựỤụṲṳṶṷṴṵɄʉｕ",
    ),
    ('v', "ṼṽṾṿƲʋｖ"),
    ('w', "ẂẃẀẁŴŵẘẄẅẆẇẈẉｗ"),
    ('y', "̊ÝýỲỳŶŷẙŸÿỸỹẎẏȲȳỶỷỴỵʏɎɏƳƴｙ"),
    ('x', "ẌẍẊẋｘ"),
    ('z', "ŹźẐẑŽžŻżẒẓẔẕƵƶȤȥʐʑⱫⱬǮǯƺｚ"),
    ('2', "２"),
    ('6', "６"),
    ('B', "Ｂ"),
    ('F', "Ｆ"),
    ('J', "Ｊ"),
    ('N', "Ｎ"),
    ('R', "Ｒ"),
    ('V', "Ｖ"),
    ('Z', "Ｚ"),
    ('1', "１"),
    ('5', "５"),
    ('9', "９"),
    ('A', "Ａ"),
    ('E', "Ｅ"),
    ('I', "Ｉ"),
    ('M', "Ｍ"),
    ('Q', "Ｑ"),
    ('U', "Ｕ"),
    ('Y', "Ｙ"),
    ('0', "０"),
    ('4', "４"),
    ('8', "８"),
    ('D', "Ｄ"),
    ('H', "Ｈ"),
    ('L', "Ｌ"),
    ('P', "Ｐ"),
    ('T', "Ｔ"),
    ('X', "Ｘ"),
    ('3', "３"),
    ('7', "７"),
    ('C', "Ｃ"),
    ('G', "Ｇ"),
    ('K', "Ｋ"),
    ('O', "Ｏ"),
    ('S', "Ｓ"),
    ('W', "Ｗ"),
    ('е', "ё"),
];

/// A combining mark (`IsDiacritic`: Unicode's Mn, the ranges met in names).
fn is_diacritic(ch: char) -> bool {
    matches!(ch, '\u{0300}'..='\u{036F}' | '\u{0483}'..='\u{0487}' | '\u{0591}'..='\u{05BD}'
        | '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{1AB0}'..='\u{1ACE}'
        | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20DC}' | '\u{FE00}'..='\u{FE0F}'
        | '\u{FE20}'..='\u{FE2F}')
}

/// `TextUtilities::RemoveAccents`.
fn remove_accents(text: &str) -> String {
    text.chars()
        .filter(|&ch| ch.is_ascii() || !is_diacritic(ch))
        .map(|ch| {
            if ch.is_ascii() {
                return ch;
            }
            ACCENTS
                .iter()
                .find(|(_, from)| from.contains(ch))
                .map_or(ch, |(to, _)| *to)
        })
        .collect()
}

/// `RegExpWordSplit`.
fn splits_words(ch: char) -> bool {
    ch.is_whitespace()
        || "@-+()[]{}<>,.:!_;\"'\0\u{AB}\u{BB}\u{2018}\u{2019}\u{201A}\u{201C}\u{201D}\u{201E}"
            .contains(ch)
}

/// `TextUtilities::PrepareSearchWords`: lower case, no accents, split.
pub fn prepare_words(query: &str) -> Vec<String> {
    remove_accents(&query.trim().to_lowercase())
        .split(splits_words)
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The words of a global posts search (`SearchSplitter`), joined: the same
/// search is asked for once.
pub fn posts_query(query: &str) -> String {
    let split = |ch: char| ch.is_whitespace() || "-+()[]{}<>,.!_;\"'\0".contains(ch);
    let text = remove_accents(&query.trim().to_lowercase());
    let words: Vec<&str> = text.split(split).filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

/// `translitRusEng`: names people know in another spelling.
const NAMES: &[(&str, &str)] = &[
    ("александр", "alexander"),
    ("филипп", "philip"),
    ("пётр", "petr"),
    ("гай", "gai"),
    ("ильин", "ilyin"),
];

fn translit_letter(ch: char) -> Option<&'static str> {
    Some(match ch {
        'а' => "a",
        'б' => "b",
        'в' => "v",
        'г' | 'ґ' => "g",
        'д' => "d",
        'е' | 'э' => "e",
        'є' => "ye",
        'ё' => "yo",
        'ж' => "zh",
        'з' => "z",
        'й' | 'ы' => "y",
        'ї' => "yi",
        'и' | 'і' => "i",
        'к' => "k",
        'л' => "l",
        'м' => "m",
        'н' => "n",
        'о' => "o",
        'п' => "p",
        'р' => "r",
        'с' => "s",
        'т' => "t",
        'у' => "u",
        'ў' => "w",
        'ф' => "f",
        'х' => "kh",
        'ц' => "ts",
        'ч' => "ch",
        'ш' => "sh",
        'щ' => "sch",
        'ъ' | 'ь' => "",
        'ю' => "yu",
        'я' => "ya",
        _ => return None,
    })
}

/// `translitRusEng`, in lower case (the words are lowered anyway). Only a
/// capital `Й` differs from its small letter: it is "j".
fn translit(text: &str) -> String {
    let lower = text.to_lowercase();
    if let Some((_, name)) = NAMES.iter().find(|(rus, _)| *rus == lower) {
        return (*name).to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        // Pairs are looked up as written: small letters, but "Ый" too.
        let pair = match (ch, chars.peek()) {
            ('Ы' | 'ы', Some('й')) | ('и', Some('й')) => Some("y"),
            ('и', Some('я')) => Some("ia"),
            ('к', Some('с')) => Some("x"),
            ('ь', Some('е')) => Some("ye"),
            _ => None,
        };
        if let Some(pair) = pair {
            chars.next();
            out.push_str(pair);
        } else if ch == 'Й' {
            out.push('j');
        } else {
            let low = ch.to_lowercase().next().unwrap_or(ch);
            // `Ъ` and `Ь` have no capital in the table: they stay letters.
            match translit_letter(low).filter(|t| !t.is_empty() || ch == low) {
                Some(t) => out.push_str(t),
                None => out.push(ch),
            }
        }
    }
    out
}

const ENGLISH: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.";
const RUSSIAN: &str = "йцукенгшщзхъфывапролджэячсмитьбю";
const UKRAINIAN: &str = "йцукенгшщзхїфівапролджєячсмитьбю";

/// `switchKeyboardLayout`: the text as typed with the other layout on.
fn switch_layout(text: &str, other: &str) -> String {
    text.chars()
        .map(|ch| {
            let find = |from: &str, to: &str| {
                let at = from.chars().position(|c| c == ch)?;
                to.chars().nth(at)
            };
            find(ENGLISH, other)
                .or_else(|| find(other, ENGLISH))
                .unwrap_or(ch)
        })
        .collect()
}

/// `rusKeyboardLayoutSwitch`.
fn switch_layouts(text: &str) -> String {
    let rus = switch_layout(text, RUSSIAN);
    let ukr = switch_layout(text, UKRAINIAN);
    if rus == ukr {
        rus
    } else {
        format!("{rus} {ukr}")
    }
}

/// `PeerData::fillNames`: the words a chat is found by: its name (also
/// transliterated), its username and `extra` ("Saved Messages"), all of them
/// also as typed with the wrong keyboard layout.
pub fn name_words(name: &str, username: Option<&str>, extra: &[&str]) -> Vec<String> {
    let mut list = vec![remove_accents(name)];
    let russian = |c: char| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё');
    if list[0].contains(russian) {
        list.push(translit(&list[0]));
    }
    list.extend(username.map(remove_accents));
    list.extend(extra.iter().map(|e| remove_accents(e)));
    // Lowered first: the layouts' tables map each case to itself.
    let index = list.join(" ").to_lowercase();
    let mut words = prepare_words(&format!("{index} {}", switch_layouts(&index)));
    words.sort_unstable();
    words.dedup();
    words
}

/// `MatchesNameWords`: every word of the query begins one of the name's.
pub fn matches(names: &[String], words: &[String]) -> bool {
    !words.is_empty()
        && words
            .iter()
            .all(|w| names.iter().any(|n| n.starts_with(w.as_str())))
}

/// A `#hashtag` or `$CASHTAG` query (`IsHashOrCashtagSearchQuery`): people
/// are not searched for it.
pub fn is_tag(query: &str) -> bool {
    let query = query.trim();
    if let Some(tag) = query.strip_prefix('#') {
        !tag.contains(char::is_whitespace)
    } else if let Some(tag) = query.strip_prefix('$') {
        tag.chars().all(|c| c.is_ascii_uppercase())
    } else {
        false
    }
}

/// `ConvertPeerSearchQuery`: a link to a chat asks for its username.
pub fn peer_query(query: &str) -> String {
    let trimmed = query.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let path = ["t.me/", "telegram.me/", "telegram.dog/"]
        .iter()
        .find_map(|host| rest.strip_prefix(host));
    let name = path
        .map(|p| p.split(['/', '?', '#']).next().unwrap_or(""))
        .filter(|n| n.len() > 1 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    // Links of other kinds (`t.me/addlist/...`) are not usernames.
    const OTHER: &[&str] = &[
        "addlist",
        "addstickers",
        "addemoji",
        "addtheme",
        "addstyle",
        "bg",
        "boost",
        "c",
        "contact",
        "giftcode",
        "invoice",
        "joinchat",
        "login",
        "m",
        "nft",
        "proxy",
        "setlanguage",
        "share",
        "socks",
    ];
    match name {
        Some(n) if !OTHER.contains(&n) => n.to_string(),
        _ => query.to_string(),
    }
}

/// `FindSearchQueryHighlight`: where `word` is in `text` (both lower case), at
/// a word's beginning. Without the word itself, a word that shares at least
/// half of it (another ending of the same word), to its end.
fn highlight(text: &str, word: &str) -> Option<std::ops::Range<usize>> {
    let starts =
        |at: &usize| (text[..*at].chars().next_back()).is_none_or(|c| !c.is_alphanumeric());
    let find = |part: &str| (text.match_indices(part).map(|(at, _)| at)).find(starts);
    let ends = |at: usize| (text[at..].chars().next()).is_none_or(|c| !c.is_alphanumeric());
    if let Some(at) = find(word)
        && ends(at + word.len())
    {
        return Some(at..at + word.len());
    }
    let chars: Vec<usize> = word.char_indices().map(|(i, _)| i).collect();
    let cut = chars.len() / 2;
    find(&word[..chars.get(chars.len() - cut).copied().unwrap_or(word.len())])?;
    let at = (0..=cut)
        .filter_map(|k| find(&word[..chars.get(chars.len() - k).copied().unwrap_or(word.len())]))
        .next()?;
    let len = text[at..]
        .find(|c: char| !c.is_alphanumeric())
        .unwrap_or(text.len() - at);
    Some(at..at + len)
}

/// `text` in lower case, and where each byte of it came from.
fn lowered(text: &str) -> (String, Vec<usize>) {
    let mut lower = String::with_capacity(text.len());
    let mut from = Vec::with_capacity(text.len() + 1);
    for (at, ch) in text.char_indices() {
        for l in ch.to_lowercase() {
            lower.push(l);
            from.resize(lower.len(), at);
        }
    }
    from.push(text.len());
    (lower, from)
}

/// `FindSearchQueryHighlight`: the part of a message its search highlights,
/// the whole query or the first of its words that is there.
pub fn first_highlight(text: &str, query: &str) -> Option<std::ops::Range<usize>> {
    let (lower, from) = lowered(text);
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    let alone = |r: &std::ops::Range<usize>| {
        let outside = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        outside(lower[..r.start].chars().next_back()) && outside(lower[r.end..].chars().next())
    };
    let whole = (lower.match_indices(&query))
        .map(|(at, _)| at..at + query.len())
        .find(alone);
    let r = whole.or_else(|| {
        (query.split(|c: char| !c.is_alphanumeric()))
            .filter(|w| !w.is_empty())
            .find_map(|word| highlight(&lower, word))
    })?;
    Some(from[r.start]..from[r.end])
}

/// `FindSearchQueryHighlight` for each word of `query`: byte ranges of `text`.
pub fn highlights(text: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    let (lower, from) = lowered(text);
    let mut found: Vec<std::ops::Range<usize>> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .filter_map(|word| {
            let r = highlight(&lower, word)?;
            Some(from[r.start]..from[r.end])
        })
        .collect();
    found.sort_by_key(|r| r.start);
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for r in found {
        match out.last_mut() {
            Some(last) if r.start < last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

// ----- Requests -----

/// Whom `contacts.search` looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PeerScope {
    All,
    Channels,
    Bots,
}

/// Which chats' messages are searched (`ChatTypeFilter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ChatFilter {
    #[default]
    All,
    Private,
    Groups,
    Channels,
}

/// What `messages.searchGlobal` is asked for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    Messages {
        filter: ChatFilter,
        from_archive: bool,
    },
    /// Posts of channels (the Channels tab), archived ones too.
    ChannelPosts,
    /// A media tab without the archive (`PrepareGlobalMediaRequest`).
    Media(MediaFilter),
    /// Photos or videos by a query: `Media`'s request, shown as messages in a
    /// list (`Suggestions::requestSearchList`).
    MediaMessages(MediaFilter),
    /// Only the archive's chats (`ChatSearchTab::Archive`).
    Archive,
    /// Only a community's chats (`ChatSearchTab::ThisCommunity`).
    Community(PeerKey),
    /// Posts of all public channels (`PostsSearch`): [`posts`].
    Posts,
    /// One chat (`ChatSearchTab::ThisPeer`), its topic (`ThisTopic`), only
    /// what `from` wrote: [`in_chat`].
    InChat {
        peer: PeerKey,
        topic: Option<i32>,
        from: Option<PeerKey>,
        /// Saved Messages with all of these tags.
        tags: Vec<ReactionKey>,
    },
}

/// `searchPostsFlood`: how many global searches are left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PostsFlood {
    pub per_day: i32,
    pub left: i32,
    /// When the next free one comes (0: not known).
    pub next_free: i32,
    /// What one more costs.
    pub stars: i64,
    /// This query was searched before: it costs nothing.
    pub query_is_free: bool,
}

impl PostsFlood {
    fn of(flood: &enums::SearchPostsFlood) -> Self {
        let enums::SearchPostsFlood::SearchPostsFlood(f) = flood;
        Self {
            per_day: f.total_daily,
            left: f.remains.max(0),
            next_free: f.wait_till.unwrap_or(0),
            stars: f.stars_amount,
            query_is_free: f.query_is_free,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaFilter {
    Photo,
    Video,
    Link,
    File,
    Music,
    /// Voice and round video messages.
    RoundVoice,
    /// These only in a profile's shared media.
    Gif,
    Poll,
    Voice,
    Round,
    /// What was forwarded from a chat to Saved Messages (not a filter of the server).
    Saved,
}

/// Which page of a list is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageAt {
    /// Older than this message (0: the newest ones).
    Older(i32),
    /// Newer than this message.
    Newer(i32),
    /// Sent before this time.
    Till(i32),
}

impl MediaFilter {
    pub(crate) fn tl(self) -> enums::MessagesFilter {
        match self {
            MediaFilter::Photo => enums::MessagesFilter::InputMessagesFilterPhotos,
            MediaFilter::Video => enums::MessagesFilter::InputMessagesFilterVideo,
            MediaFilter::Link => enums::MessagesFilter::InputMessagesFilterUrl,
            MediaFilter::File => enums::MessagesFilter::InputMessagesFilterDocument,
            MediaFilter::Music => enums::MessagesFilter::InputMessagesFilterMusic,
            MediaFilter::RoundVoice => enums::MessagesFilter::InputMessagesFilterRoundVoice,
            MediaFilter::Gif => enums::MessagesFilter::InputMessagesFilterGif,
            MediaFilter::Poll => enums::MessagesFilter::InputMessagesFilterPoll,
            MediaFilter::Voice => enums::MessagesFilter::InputMessagesFilterVoice,
            MediaFilter::Round => enums::MessagesFilter::InputMessagesFilterRoundVideo,
            MediaFilter::Saved => enums::MessagesFilter::InputMessagesFilterEmpty,
        }
    }
}

/// Where the next page begins.
#[derive(Debug, Clone, PartialEq)]
pub struct Cursor {
    pub rate: i32,
    pub peer: PeerKey,
    pub input: Option<enums::InputPeer>,
    pub id: i32,
}

#[derive(Debug, Default)]
pub struct FoundMessages {
    pub rows: Vec<MessageRow>,
    /// How many there are (`count`).
    pub total: i32,
    /// `None`: that was all.
    pub next: Option<Cursor>,
    pub peers: Vec<PeerRow>,
    /// What a global posts search left.
    pub flood: Option<PostsFlood>,
}

#[derive(Debug, Default)]
pub struct FoundPeers {
    pub mine: Vec<PeerKey>,
    pub global: Vec<PeerKey>,
    pub peers: Vec<PeerRow>,
}

fn peer_rows(users: &[enums::User], chats: &[enums::Chat]) -> Vec<PeerRow> {
    users
        .iter()
        .filter_map(convert::user_row)
        .chain(chats.iter().filter_map(convert::chat_row))
        .collect()
}

/// `PeerSearch::requestPeers`.
pub async fn peers(client: &Client, query: &str, scope: PeerScope) -> Result<FoundPeers> {
    let enums::contacts::Found::Found(f) = client
        .invoke(&functions::contacts::Search {
            broadcasts: scope == PeerScope::Channels,
            bots: scope == PeerScope::Bots,
            q: query.to_string(),
            limit: if scope == PeerScope::All {
                PEOPLE_LIMIT
            } else {
                TYPED_LIMIT
            },
        })
        .await?;
    Ok(FoundPeers {
        mine: f.my_results.iter().map(convert::peer_key).collect(),
        global: f.results.iter().map(convert::peer_key).collect(),
        peers: peer_rows(&f.users, &f.chats),
    })
}

/// `messages.searchGlobal`: a page after `after` (the first one without).
pub async fn messages(
    client: &Client,
    query: &str,
    scope: Scope,
    community: Option<enums::InputChannel>,
    after: Option<Cursor>,
) -> Result<FoundMessages> {
    let (broadcasts, groups, users) = match scope {
        Scope::Messages { filter, .. } => (
            filter == ChatFilter::Channels,
            filter == ChatFilter::Groups,
            filter == ChatFilter::Private,
        ),
        Scope::ChannelPosts => (true, false, false),
        _ => (false, false, false),
    };
    let folder_id = match scope {
        Scope::Messages { from_archive, .. } => (!from_archive).then_some(0),
        Scope::ChannelPosts | Scope::Community(_) => None,
        Scope::Archive => Some(crate::ARCHIVE_FOLDER),
        Scope::Media(_) | Scope::MediaMessages(_) | Scope::Posts | Scope::InChat { .. } => Some(0),
    };
    let filter = match scope {
        Scope::Media(f) | Scope::MediaMessages(f) => f.tl(),
        _ => enums::MessagesFilter::InputMessagesFilterEmpty,
    };
    let media = matches!(scope, Scope::Media(_) | Scope::MediaMessages(_));
    let rate = after.as_ref().map_or(0, |c| c.rate);
    let answer = client
        .invoke(&functions::messages::SearchGlobal {
            broadcasts_only: broadcasts,
            groups_only: groups,
            users_only: users,
            folder_id,
            community,
            q: query.to_string(),
            filter,
            min_date: 0,
            max_date: 0,
            offset_rate: rate,
            offset_peer: after
                .as_ref()
                .and_then(|c| c.input.clone())
                .unwrap_or(enums::InputPeer::Empty),
            offset_id: after.as_ref().map_or(0, |c| c.id),
            limit: match (media, &after) {
                (false, _) => PER_PAGE,
                (true, None) => 0,
                (true, Some(_)) => MEDIA_PER_PAGE,
            },
        })
        .await?;
    // The lists of `Suggestions` (`searchListReceived`).
    Ok(found(
        answer,
        after,
        !matches!(
            scope,
            Scope::Messages { .. } | Scope::Archive | Scope::Community(_)
        ),
    ))
}

/// `channels.checkSearchPostsFlood`.
pub async fn posts_flood(client: &Client, query: &str) -> Result<PostsFlood> {
    let flood = client
        .invoke(&functions::channels::CheckSearchPostsFlood {
            query: Some(query.to_string()),
        })
        .await?;
    Ok(PostsFlood::of(&flood))
}

/// `channels.searchPosts` (`PostsSearch::requestSearch`): a page after `after`.
/// Only free searches: paid ones are never allowed here.
pub async fn posts(client: &Client, query: &str, after: Option<Cursor>) -> Result<FoundMessages> {
    let was = after.as_ref().map_or(0, |c| c.rate);
    let answer = client
        .invoke(&functions::channels::SearchPosts {
            hashtag: None,
            query: Some(query.to_string()),
            offset_rate: was,
            offset_peer: after
                .as_ref()
                .and_then(|c| c.input.clone())
                .unwrap_or(enums::InputPeer::Empty),
            offset_id: after.as_ref().map_or(0, |c| c.id),
            limit: PER_PAGE,
            allow_paid_stars: None,
        })
        .await?;
    // Until an empty page, whatever the rate says.
    let (rate, flood) = match &answer {
        enums::messages::Messages::Slice(m) => (
            Some(m.next_rate.unwrap_or(was)),
            m.search_flood.as_ref().map(PostsFlood::of),
        ),
        enums::messages::Messages::ChannelMessages(_) => (Some(was), None),
        _ => (None, None),
    };
    let mut found = found(answer, after.clone(), true);
    found.flood = flood;
    found.next = rate
        .zip(found.rows.last())
        .map(|(rate, last)| cursor(rate, last, &found.peers))
        .filter(|c| after.as_ref() != Some(c));
    Ok(found)
}

fn cursor(rate: i32, last: &MessageRow, peers: &[PeerRow]) -> Cursor {
    Cursor {
        rate,
        peer: last.peer,
        input: peers
            .iter()
            .find(|p| p.key == last.peer)
            .and_then(|p| convert::input_peer(p.key, p.access_hash)),
        id: last.id,
    }
}

/// `Widget::searchReceived` / `ParseGlobalMediaResult`: the messages and
/// whether more follow.
fn found(answer: enums::messages::Messages, after: Option<Cursor>, media: bool) -> FoundMessages {
    let (messages, chats, users, total, rate) = match answer {
        enums::messages::Messages::Messages(m) => {
            let total = m.messages.len() as i32;
            (m.messages, m.chats, m.users, total, None)
        }
        enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users, m.count, m.next_rate),
        enums::messages::Messages::ChannelMessages(m) => {
            (m.messages, m.chats, m.users, m.count, None)
        }
        enums::messages::Messages::NotModified(_) => return FoundMessages::default(),
    };
    let rows: Vec<MessageRow> = messages.iter().filter_map(convert::message_row).collect();
    let peers = peer_rows(&users, &chats);
    // Finished when the rate didn't move (`nextRate` not updated); the media
    // lists go on while there is one.
    let was = after.as_ref().map_or(0, |c| c.rate);
    let next = rate
        .filter(|&r| if media { r != 0 } else { r != was })
        .zip(rows.last())
        .map(|(rate, last)| cursor(rate, last, &peers))
        // The same page again: the list has ended (`requestCursors`).
        .filter(|c| after.as_ref() != Some(c));
    FoundMessages {
        rows,
        total,
        next,
        peers,
        flood: None,
    }
}

/// The chat's messages by a query (`messages.search`, `Widget::searchInPeer`),
/// a page older than `offset_id` (0: the newest).
#[allow(clippy::too_many_arguments)]
pub async fn in_chat(
    client: &Client,
    input: enums::InputPeer,
    from: Option<enums::InputPeer>,
    topic: Option<i32>,
    tags: &[ReactionKey],
    query: &str,
    offset_id: i32,
) -> Result<FoundMessages> {
    let filter = enums::MessagesFilter::InputMessagesFilterEmpty;
    let narrow = (topic, filter, PER_PAGE);
    search_page(
        client,
        input,
        from,
        narrow,
        tags,
        query,
        PageAt::Older(offset_id),
    )
    .await
}

/// The same for one kind of media: `(topic, filter, limit)`.
pub(crate) async fn in_chat_filtered(
    client: &Client,
    input: enums::InputPeer,
    narrow: (Option<i32>, enums::MessagesFilter, i32),
    query: &str,
    at: PageAt,
) -> Result<FoundMessages> {
    search_page(client, input, None, narrow, &[], query, at).await
}

async fn search_page(
    client: &Client,
    input: enums::InputPeer,
    from: Option<enums::InputPeer>,
    (topic, filter, limit): (Option<i32>, enums::MessagesFilter, i32),
    tags: &[ReactionKey],
    query: &str,
    at: PageAt,
) -> Result<FoundMessages> {
    let (offset_id, add_offset, max_date) = match at {
        PageAt::Older(id) => (id, 0, 0),
        PageAt::Newer(id) => (id, -limit, 0),
        PageAt::Till(date) => (0, 0, date),
    };
    let answer = client
        .invoke(&functions::messages::Search {
            peer: input.clone(),
            q: query.to_string(),
            from_id: from,
            saved_peer_id: None,
            saved_reaction: (!tags.is_empty()).then(|| tags.iter().map(ReactionKey::tl).collect()),
            top_msg_id: topic,
            filter,
            min_date: 0,
            max_date,
            offset_id,
            add_offset,
            limit,
            max_id: 0,
            min_id: 0,
            hash: 0,
        })
        .await?;
    Ok(whole_or_page(answer, input, offset_id > 0 || max_date > 0))
}

/// The messages sent to Saved Messages from `from` (`Data::SavedSublist`).
pub(crate) async fn saved_from(
    client: &Client,
    from: enums::InputPeer,
    query: &str,
    before: i32,
    limit: i32,
) -> Result<FoundMessages> {
    let answer = if query.is_empty() {
        client
            .invoke(&functions::messages::GetSavedHistory {
                parent_peer: None,
                peer: from,
                offset_id: before,
                offset_date: 0,
                add_offset: 0,
                limit,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?
    } else {
        client
            .invoke(&functions::messages::Search {
                peer: enums::InputPeer::InputPeerSelf,
                q: query.to_string(),
                from_id: None,
                saved_peer_id: Some(from),
                saved_reaction: None,
                top_msg_id: None,
                filter: enums::MessagesFilter::InputMessagesFilterEmpty,
                min_date: 0,
                max_date: 0,
                offset_id: before,
                add_offset: 0,
                limit,
                max_id: 0,
                min_id: 0,
                hash: 0,
            })
            .await?
    };
    Ok(whole_or_page(
        answer,
        enums::InputPeer::InputPeerSelf,
        before > 0,
    ))
}

fn whole_or_page(
    answer: enums::messages::Messages,
    input: enums::InputPeer,
    further: bool,
) -> FoundMessages {
    // Everything in one answer: there is no next page.
    let whole = matches!(answer, enums::messages::Messages::Messages(_));
    let mut found = found(answer, None, false);
    let more = !whole && (further || found.total > found.rows.len() as i32);
    found.next = found.rows.last().filter(|_| more).map(|last| Cursor {
        rate: 0,
        peer: last.peer,
        input: Some(input),
        id: last.id,
    });
    found
}

/// How many members "Show messages from" loads at once
/// (`kParticipantsPerPage`).
const MEMBERS_LIMIT: i32 = 200;

/// A group's members for "Show messages from": a supergroup's by a query (the
/// recent ones without it), all of a basic group's.
pub async fn members(
    client: &Client,
    group: &enums::InputPeer,
    query: &str,
) -> Result<Vec<PeerRow>> {
    let users = match group {
        enums::InputPeer::Chat(c) => {
            let enums::messages::ChatFull::ChatFull(full) = client
                .invoke(&functions::messages::GetFullChat { chat_id: c.chat_id })
                .await?;
            // `users` may bring others too (whoever invited).
            let ids: Vec<i64> = match &full.full_chat {
                enums::ChatFull::ChatFull(c) => match &c.participants {
                    enums::ChatParticipants::ChatParticipants(p) => {
                        p.participants.iter().map(participant_id).collect()
                    }
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            };
            let rows: Vec<PeerRow> = full.users.iter().filter_map(convert::user_row).collect();
            return Ok(rows
                .into_iter()
                .filter(|r| ids.contains(&r.key.id))
                .collect());
        }
        enums::InputPeer::Channel(c) => {
            let filter = if query.is_empty() {
                enums::ChannelParticipantsFilter::ChannelParticipantsRecent
            } else {
                types::ChannelParticipantsSearch { q: query.into() }.into()
            };
            let answer = client
                .invoke(&functions::channels::GetParticipants {
                    channel: types::InputChannel {
                        channel_id: c.channel_id,
                        access_hash: c.access_hash,
                    }
                    .into(),
                    filter,
                    offset: 0,
                    limit: MEMBERS_LIMIT,
                    hash: 0,
                })
                .await?;
            match answer {
                enums::channels::ChannelParticipants::ChannelParticipants(p) => p.users,
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    };
    Ok(users.iter().filter_map(convert::user_row).collect())
}

fn participant_id(p: &enums::ChatParticipant) -> i64 {
    match p {
        enums::ChatParticipant::ChatParticipant(p) => p.user_id,
        enums::ChatParticipant::Creator(p) => p.user_id,
        enums::ChatParticipant::Admin(p) => p.user_id,
    }
}

/// A day's picture in the calendar: the first photo or video the server
/// names for it.
#[derive(Debug, Clone, PartialEq)]
pub struct DayPicture {
    /// The message and its date.
    pub id: i32,
    pub date: i32,
    pub file: Option<crate::media::FileLoc>,
    /// The tiny inline picture, with the photo's or the document's id.
    pub stripped: Option<(i64, Vec<u8>)>,
}

impl DayPicture {
    /// `SearchCalendarController::collectDayMedia`: photos and video files.
    pub fn of(id: i32, date: i32, media: &crate::media::MediaView) -> Option<Self> {
        use crate::media::{DocKind, MediaView};
        let (file, stripped) = match media {
            MediaView::Photo { photo, .. } => (
                photo.small().map(|s| photo.file(s)),
                photo.stripped.clone().map(|b| (photo.id, b)),
            ),
            MediaView::Document { doc, .. } if doc.kind == DocKind::Video => (
                doc.thumb().map(|t| doc.thumb_file(t)),
                doc.stripped.clone().map(|b| (doc.id, b)),
            ),
            _ => return None,
        };
        (file.is_some() || stripped.is_some()).then_some(Self {
            id,
            date,
            file,
            stripped,
        })
    }
}

/// How many pages of a month are asked for at most.
const CALENDAR_PAGES: usize = 12;

/// `messages.getSearchResultsCalendar` for photos and videos from `since` to
/// `till`, the newest first (`SearchCalendarController::performMonthRequest`).
pub async fn day_pictures(
    client: &Client,
    input: enums::InputPeer,
    filter: Option<MediaFilter>,
    since: i32,
    till: i32,
) -> Result<Vec<DayPicture>> {
    let filter = filter.map_or(
        enums::MessagesFilter::InputMessagesFilterPhotoVideo,
        MediaFilter::tl,
    );
    let mut found = Vec::new();
    let (mut offset_id, mut offset_date) = (0, till);
    for _ in 0..CALENDAR_PAGES {
        let enums::messages::SearchResultsCalendar::SearchResultsCalendar(page) = client
            .invoke(&functions::messages::GetSearchResultsCalendar {
                peer: input.clone(),
                saved_peer_id: None,
                filter: filter.clone(),
                offset_id,
                offset_date,
            })
            .await?;
        found.extend(page.messages.iter().filter_map(|m| {
            let enums::Message::Message(m) = m else {
                return None;
            };
            let media = crate::media::media_view(m.media.as_ref()?)?;
            DayPicture::of(m.id, m.date, &media)
        }));
        let next = (page.min_msg_id, page.min_date);
        if next.0 == 0 || next == (offset_id, offset_date) || next.1 < since {
            break;
        }
        (offset_id, offset_date) = next;
    }
    found.retain(|d| (since..=till).contains(&d.date));
    Ok(found)
}

/// The chat's (or the topic's) first message since `date`
/// (`ApiWrap::resolveJumpToHistoryDate`): its id.
pub async fn first_since(
    client: &Client,
    input: enums::InputPeer,
    topic: Option<i32>,
    date: i32,
) -> Result<Option<i32>> {
    let offset_date = date - 1;
    let answer = match topic {
        Some(msg_id) => {
            client
                .invoke(&functions::messages::GetReplies {
                    peer: input,
                    msg_id,
                    offset_id: 0,
                    offset_date,
                    add_offset: -1,
                    limit: 1,
                    max_id: 0,
                    min_id: 0,
                    hash: 0,
                })
                .await?
        }
        None => {
            client
                .invoke(&functions::messages::GetHistory {
                    peer: input,
                    offset_id: 0,
                    offset_date,
                    add_offset: -1,
                    limit: 1,
                    max_id: 0,
                    min_id: 0,
                    hash: 0,
                })
                .await?
        }
    };
    let found = found(answer, None, false);
    Ok(found
        .rows
        .iter()
        .find(|m| m.date >= offset_date)
        .map(|m| m.id))
}

/// `contacts.getTopPeers`: the correspondents or the mini apps used, by
/// rating; `None` when the user turned the list off.
pub async fn top_peers(
    client: &Client,
    apps: bool,
) -> Result<Option<(Vec<PeerKey>, Vec<PeerRow>)>> {
    let answer = client
        .invoke(&functions::contacts::GetTopPeers {
            correspondents: !apps,
            bots_pm: false,
            bots_inline: false,
            phone_calls: false,
            forward_users: false,
            forward_chats: false,
            groups: false,
            channels: false,
            bots_app: apps,
            bots_guestchat: false,
            offset: 0,
            limit: TOP_PEERS_LIMIT,
            hash: 0,
        })
        .await?;
    Ok(match answer {
        enums::contacts::TopPeers::TopPeers(t) => {
            let list = t
                .categories
                .iter()
                .flat_map(|c| {
                    let enums::TopPeerCategoryPeers::TopPeerCategoryPeers(c) = c;
                    c.peers.iter()
                })
                .map(|p| {
                    let enums::TopPeer::TopPeer(p) = p;
                    convert::peer_key(&p.peer)
                })
                .collect();
            Some((list, peer_rows(&t.users, &t.chats)))
        }
        enums::contacts::TopPeers::Disabled => None,
        enums::contacts::TopPeers::NotModified => Some(Default::default()),
    })
}

/// "Remove from Recent" of a frequent contact or a used app
/// (`contacts.resetTopPeerRating`).
pub async fn remove_top_peer(client: &Client, peer: enums::InputPeer, app: bool) -> Result<()> {
    client
        .invoke(&functions::contacts::ResetTopPeerRating {
            category: if app {
                enums::TopPeerCategory::BotsApp
            } else {
                enums::TopPeerCategory::Correspondents
            },
            peer,
        })
        .await?;
    Ok(())
}

/// "Remove all & Disable" (`contacts.toggleTopPeers`).
pub async fn disable_top_peers(client: &Client) -> Result<()> {
    client
        .invoke(&functions::contacts::ToggleTopPeers { enabled: false })
        .await?;
    Ok(())
}

/// "Similar channels" of the Channels tab
/// (`channels.getChannelRecommendations` with no channel).
pub async fn recommended_channels(client: &Client) -> Result<Vec<PeerRow>> {
    let answer = client
        .invoke(&functions::channels::GetChannelRecommendations { channel: None })
        .await?;
    let chats = match answer {
        enums::messages::Chats::Chats(c) => c.chats,
        enums::messages::Chats::Slice(c) => c.chats,
    };
    Ok(chats
        .iter()
        .filter(|c| matches!(c, enums::Chat::Channel(c) if c.broadcast))
        .filter_map(convert::chat_row)
        .collect())
}

/// "Grossing apps" (`bots.getPopularAppBots`): a page and the next offset.
pub async fn popular_apps(client: &Client, offset: String) -> Result<(Vec<PeerRow>, String)> {
    let enums::bots::PopularAppBots::PopularAppBots(b) = client
        .invoke(&functions::bots::GetPopularAppBots {
            offset,
            limit: PER_PAGE,
        })
        .await?;
    Ok((
        b.users.iter().filter_map(convert::user_row).collect(),
        b.next_offset.unwrap_or_default(),
    ))
}

/// `contacts.getContacts`: people without a chat are found by name too.
pub async fn contacts(client: &Client) -> Result<Vec<PeerRow>> {
    Ok(
        match client
            .invoke(&functions::contacts::GetContacts { hash: 0 })
            .await?
        {
            enums::contacts::Contacts::Contacts(c) => {
                c.users.iter().filter_map(convert::user_row).collect()
            }
            enums::contacts::Contacts::NotModified => Vec::new(),
        },
    )
}

/// People again, for their online status (`RecentPeers::refreshStatuses`).
pub async fn users(client: &Client, peers: &[enums::InputPeer]) -> Result<Vec<PeerRow>> {
    let id = peers
        .iter()
        .filter_map(|p| match p {
            enums::InputPeer::User(u) => Some(enums::InputUser::InputUser(types::InputUser {
                user_id: u.user_id,
                access_hash: u.access_hash,
            })),
            _ => None,
        })
        .collect();
    let users = client.invoke(&functions::users::GetUsers { id }).await?;
    Ok(users.iter().filter_map(convert::user_row).collect())
}

impl Sync {
    /// The people and chats an answer brought are kept.
    pub fn store_peers(&mut self, peers: &[PeerRow]) -> Result<()> {
        self.store.write(|w| {
            for p in peers {
                w.put_peer(p)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// A small value kept with the cache.
    pub fn set_meta(&mut self, key: &str, value: &[u8]) -> Result<()> {
        self.store.write(|w| w.set_meta(key, value))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(name: &str, username: Option<&str>) -> Vec<String> {
        name_words(name, username, &[])
    }

    fn finds(name: &str, username: Option<&str>, query: &str) -> bool {
        matches(&words(name, username), &prepare_words(query))
    }

    #[test]
    fn words_are_split_and_folded() {
        assert_eq!(prepare_words(" Café-Bar «Été» "), ["cafe", "bar", "ete"]);
        assert_eq!(prepare_words("@some_name"), ["some", "name"]);
        assert!(prepare_words("  @ ").is_empty());
    }

    #[test]
    fn names_match_by_word_beginnings() {
        assert!(finds("Rust Programming", Some("rustlang"), "prog rus"));
        assert!(finds("Rust Programming", Some("rustlang"), "rustl"));
        assert!(!finds("Rust Programming", None, "ust"));
        // Nothing asked finds nothing.
        assert!(!finds("Rust", None, ""));
    }

    #[test]
    fn names_match_transliterated_and_in_another_layout() {
        assert!(finds("Новости", None, "novosti"));
        assert!(finds("Александр", None, "alexander"));
        // "news" typed with the Russian layout, "новости" with the English one.
        assert!(finds("News", None, "туцы"));
        assert!(finds("Новости", None, "yjdjcnb"));
        assert!(finds("Мария", None, "maria"));
    }

    #[test]
    fn saved_messages_have_their_own_words() {
        let names = name_words("Someone", None, &["Saved messages"]);
        assert!(matches(&names, &prepare_words("saved")));
    }

    #[test]
    fn tags_and_links() {
        assert!(is_tag("#rust"));
        assert!(!is_tag("#rust lang"));
        assert!(is_tag("$TON"));
        assert!(!is_tag("$ton"));
        assert_eq!(peer_query("https://t.me/durov/12"), "durov");
        assert_eq!(peer_query("t.me/addlist/abc"), "t.me/addlist/abc");
        assert_eq!(peer_query("durov"), "durov");
    }

    #[test]
    fn posts_queries_are_words() {
        assert_eq!(posts_query("  Rust-lang,  (news)! "), "rust lang news");
        assert_eq!(posts_query("#tag"), "#tag");
        assert_eq!(posts_query("..."), "");
    }

    #[test]
    fn highlights_are_word_beginnings() {
        let marked = |text: &str, query: &str| -> Vec<(usize, usize)> {
            let found = highlights(text, query);
            found.iter().map(|r| (r.start, r.end)).collect()
        };
        assert_eq!(marked("Rust, trust, rust", "RUST"), [(0, 4)]);
        assert_eq!(marked("Привет, мир", "мир"), [(14, 20)]);
        assert_eq!(marked("trust", "rust"), []);
        assert_eq!(marked("one two", "two on"), [(0, 3), (4, 7)]);
        // Another ending of the word: at least its first half, to its end.
        assert_eq!(marked("новую песню", "песня"), [(11, 21)]);
        assert_eq!(marked("the runner runs", "running"), [(4, 10)]);
        assert_eq!(marked("rough", "running"), []);
    }

    #[test]
    fn a_found_message_shows_the_phrase() {
        fn marked<'a>(text: &'a str, query: &str) -> Option<&'a str> {
            first_highlight(text, query).map(|r| &text[r])
        }
        assert_eq!(marked("two, one two three", "One two"), Some("one two"));
        assert_eq!(marked("Два слова подряд", "слова, два"), Some("слова"));
        assert_eq!(marked("nothing here", "rust"), None);
        assert_eq!(marked("nothing here", " "), None);
    }

    fn slice(ids: &[i32], next_rate: Option<i32>) -> enums::messages::Messages {
        let peer = enums::Peer::User(types::PeerUser { user_id: 5 });
        types::messages::MessagesSlice {
            inexact: false,
            count: 100,
            next_rate,
            offset_id_offset: None,
            search_flood: None,
            messages: ids
                .iter()
                .map(|&id| {
                    enums::Message::Empty(Box::new(types::MessageEmpty {
                        id,
                        peer_id: Some(peer.clone()),
                    }))
                })
                .collect(),
            topics: vec![],
            chats: vec![],
            users: vec![],
        }
        .into()
    }

    #[test]
    fn an_empty_page_ends_the_search() {
        let f = found(slice(&[], Some(7)), None, false);
        assert!(f.next.is_none());
        assert_eq!(f.total, 100);
    }
}
