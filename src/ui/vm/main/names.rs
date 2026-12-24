//! Other people's text, as the window may show it.
//!
//! Names, addresses and notes come out of a file many people write to. Every
//! one of them goes through `display_untrusted`, which takes out control
//! characters and the marks that turn the writing direction. That function
//! also cuts at 60 characters, which is right for the name of a vault in one
//! line and wrong for a note. The functions here clean with it and cut where
//! this window has to.

use gpui::SharedString;
use url::Url;

use crate::app::kinds::{self, KEY_LINE, KEY_ROLE, KEY_SID};
use crate::app::search::rank::identifier_view;
use crate::app::search::{start_of, whole};
use crate::domain::{CustomField, VaultEntry, web_address};
use crate::launch::sap::{KEY_CLIENT, KEY_EXPERT, KEY_HOST, KEY_INSTANCE, KEY_LANG, KEY_USER};
use crate::ui::shown::paragraphs;
use crate::ui::vm::panel::{NAME_MAX, display_untrusted};

/// The most characters of a title, a user or a host this window holds. The
/// view cuts to the width it has and VoiceOver reads the whole name, so this
/// is no matter of looks: it only keeps a name of a million characters out
/// of every row.
const LONGEST: usize = 200;

/// The most of a value or an address this window looks at, in bytes. A longer
/// one is hidden like a password. The checks below read a value many times,
/// for every entry and with every change of the vault, and nobody wrote so
/// much by hand; but only the whole of a value says that it is no secret.
const LOOKED_AT: usize = 100_000;

/// `text` cleaned and whole.
pub(super) fn cleaned(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // Pieces that `display_untrusted` never cuts.
    while !rest.is_empty() {
        let end = rest
            .char_indices()
            .nth(NAME_MAX)
            .map_or(rest.len(), |(at, _)| at);
        let (piece, after) = rest.split_at(end);
        out.push_str(&display_untrusted(piece));
        rest = after;
    }
    out
}

/// A name for one place in the window, without spaces around it. Of a very
/// long text it reads only the start.
pub(super) fn name(text: &str) -> SharedString {
    let shown = cleaned(start_of(text));
    let shown = shown.trim();
    match shown.char_indices().nth(LONGEST) {
        None if whole(text).is_some() => shown.to_string().into(),
        None => format!("{shown}\u{2026}").into(),
        Some((end, _)) => format!("{}\u{2026}", shown[..end].trim_end()).into(),
    }
}

/// [`name`], or `None` when nothing is left to show.
pub(super) fn some_name(text: &str) -> Option<SharedString> {
    let shown = name(text);
    (!shown.is_empty()).then_some(shown)
}

/// A note, cleaned line by line. The line breaks stay, a tab becomes a space,
/// and empty lines at both ends go. `None` for a note that says nothing. Only
/// one that nobody has written is cut ([`paragraphs`]); the vault keeps the
/// whole.
pub(super) fn notes(text: &str) -> Option<SharedString> {
    let text = paragraphs(text).replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| cleaned(&line.replace('\t', " ")).trim_end().to_string())
        .collect();
    let first = lines.iter().position(|line| !line.is_empty())?;
    let last = lines.iter().rposition(|line| !line.is_empty())?;
    Some(lines[first..=last].join("\n").into())
}

/// An address as the window shows it: the host of a website, with its port
/// when it has one of its own, and the scheme before the host of any other
/// address. Nothing else of it is shown. A user, a password, a seed or a
/// token can stand in every other part, and a password there belongs to
/// nobody's screen.
///
/// `None` when there is no address, and when nobody can tell for certain
/// which part of it is the host, as in one that cannot be read whole
/// ([`web_address::read`]). The page then says that there is an address and
/// hides it like a password.
pub(super) fn address(url: &str) -> Option<SharedString> {
    let url = &*web_address::with_two_slashes(web_address::read(url).ok()?);
    if url.is_empty() || is_a_seed(url) {
        return None;
    }
    let (start, end) = authority(url);
    let host = &url[start..end];
    // A token can have slashes in it as well, and then it begins like a host.
    if host.is_empty() || is_a_token(host) || start == 0 && !host.contains('.') && is_a_token(url) {
        return None;
    }
    // In `https://nas.example:5001/of/n@example` this `@` belongs to the
    // path. In `https://nora:12/secret@nas.example` it ends a login whose
    // password has a `/` nobody escaped, and what looks like the host and its
    // port is the user and the start of the password.
    if url[end..].contains('@') && !only_names_a_profile(&url[start..end], &url[end..]) {
        return None;
    }
    let parsed = web_address::website(url).or_else(|| Url::parse(url).ok())?;
    let Some(host) = parsed.host_str() else {
        // `sap.example:8000/start` reads like the scheme `sap.example`. The
        // number is a port or a PIN, so only what is before it is shown.
        let (host, port) = url[start..end].split_once(':')?;
        let is_port = !port.is_empty() && port.bytes().all(|digit| digit.is_ascii_digit());
        return some_name(host).filter(|_| start == 0 && is_port && is_host(host));
    };
    if !is_host(host) {
        return None;
    }
    let host = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    some_name(&match parsed.scheme() {
        "http" | "https" => host,
        scheme => format!("{scheme}://{host}"),
    })
}

/// Whether each `@` after the host starts a part of the path, as in
/// `https://video.example/@nora`. Many websites write a profile like this.
/// The host has to be one beyond doubt: it has a dot, and nothing in it can
/// be the end of a user or the start of a password.
fn only_names_a_profile(host: &str, rest: &str) -> bool {
    host.contains('.')
        && !host.contains([':', '@'])
        && rest
            .match_indices('@')
            .all(|(at, _)| rest[..at].ends_with('/'))
}

/// Whether a host is made of what hosts are made of. The parser also takes
/// `server=db;password=secret` for one.
fn is_host(host: &str) -> bool {
    let address = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'));
    match address {
        Some(address) => address
            .chars()
            .all(|sign| sign.is_ascii_hexdigit() || ".:".contains(sign)),
        None => {
            !host.is_empty()
                && host
                    .chars()
                    .all(|sign| sign.is_alphanumeric() || "-._".contains(sign))
        }
    }
}

/// Where the part of an address that names the host begins and ends.
/// Browsers take a backslash for a slash.
fn authority(text: &str) -> (usize, usize) {
    let is_scheme = |text: &str| {
        text.is_empty()
            || text.strip_suffix(':').is_some_and(|name| {
                name.chars()
                    .all(|sign| sign.is_ascii_alphanumeric() || "+-.".contains(sign))
            })
    };
    let start = text
        .find("//")
        .filter(|at| is_scheme(&text[..*at]))
        .map_or(0, |at| at + 2);
    let end = text[start..]
        .find(['/', '\\', '?', '#'])
        .map_or(text.len(), |at| start + at);
    (start, end)
}

// ---------------------------------------------- secrets nobody marked --

/// What the window reads of an entry to say what it is: the copy the search
/// makes for that ([`identifier_view`]), without the fields that hold a secret.
/// An SAP system without a protected password in its host reads the same as one
/// whose host is protected.
pub(super) fn shown(entry: &VaultEntry) -> VaultEntry {
    let holds_none = |field: &&CustomField| !holds_a_secret(&field.key, &field.value);
    VaultEntry {
        // The whole of a value says whether it holds one, not its start.
        custom_fields: kinds::unprotected_fields(entry)
            .filter(holds_none)
            .cloned()
            .collect(),
        ..identifier_view(entry)
    }
}

/// Whether a field somebody added has to stay hidden although the vault does
/// not mark it as protected: it is called a password, a key or a seed, or a
/// text in it looks like one or carries one.
///
/// Where nobody can tell it is hidden. The page treats it like a password, so
/// the eye still shows it and a copy still takes it; a password that was
/// shown cannot be taken back.
pub(super) fn holds_a_secret(key: &str, value: &str) -> bool {
    key.len() > LOOKED_AT
        || value.len() > LOOKED_AT
        || !is_read_for_sap(key) && names_a_secret(key)
        || !is_plain(value)
            && (is_a_seed(value)
                || carries_a_login(value)
                || carries_a_token(value)
                || has_a_token(value)
                || names_its_secret(value)
                || is_a_command_with_a_password(value)
                || is_a_route_with_a_password(value))
}

/// Whether nothing is in `text`. A text that is too long to look at has
/// something in it, if only blanks.
pub(super) fn is_blank(text: &str) -> bool {
    text.len() <= LOOKED_AT && text.trim().is_empty()
}

/// Whether a field somebody added is hidden: because the vault says so, or
/// because it holds a secret all the same.
pub(super) fn is_secret(field: &CustomField) -> bool {
    field.protected || holds_a_secret(&field.key, &field.value)
}

/// Whether `key` is one of the fields FerrisPass keeps an SAP system in. None
/// of them is called what a secret is called.
pub(super) fn is_read_for_sap(key: &str) -> bool {
    [
        KEY_HOST,
        KEY_INSTANCE,
        KEY_USER,
        KEY_LANG,
        KEY_CLIENT,
        KEY_EXPERT,
        KEY_SID,
        KEY_ROLE,
        KEY_LINE,
    ]
    .contains(&key)
}

/// Whether a value is a short word, a number or a host: too short for a seed
/// or a token, and without the signs that every other form of a secret has.
/// Most values are. Every field of every entry is looked at when a vault
/// changes, and this keeps that short.
fn is_plain(value: &str) -> bool {
    let is_plain = |sign: u8| sign.is_ascii_alphanumeric() || b" ._".contains(&sign);
    value.len() < 16 && value.bytes().all(is_plain)
}

/// Whether a field, or a part of a text, is called what secrets are called,
/// the seed of a one-time code above all. KeePassXC, KeePass, KeeOtp,
/// KeeTrayTOTP, 1Password and Bitwarden each have their own names for it, so
/// this looks at the words in them. A short word counts only as a whole one:
/// "Shipping" has no PIN in it and a "Secretary" keeps no secret.
fn names_a_secret(name: &str) -> bool {
    /// No other word has one of these in it.
    const ANYWHERE: [&str; 7] = [
        "password",
        "passwort",
        "passwört",
        "passphrase",
        "passcode",
        "passwd",
        "kennwort",
    ];
    /// Also written in one with what they open: "clientsecret".
    const AT_THE_END: [&str; 3] = ["secret", "token", "otp"];
    const WHOLE: [&str; 24] = [
        "pass",
        "pw",
        "pwd",
        "pin",
        "pincode",
        "puk",
        "2fa",
        "mfa",
        "authenticator",
        "authorization",
        "bearer",
        "jwt",
        "hmac",
        "psk",
        "credential",
        "credentials",
        "secrets",
        "tokens",
        "seed",
        "geheim",
        "geheimnis",
        "geheimzahl",
        "schlüssel",
        "schluessel",
    ];
    /// Written with or without a space or a dash between them, and with more
    /// after them: "API Key (Prod)", "api_key_prod", "SSHKeys".
    const TOGETHER: [&str; 28] = [
        "twofactor",
        "zweifaktor",
        "onetimecode",
        "einmalcode",
        "recoverycode",
        "backupcode",
        "apikey",
        "accesskey",
        "authkey",
        "privatekey",
        "secretkey",
        "sharedkey",
        "masterkey",
        "recoverykey",
        "signingkey",
        "encryptionkey",
        "licensekey",
        "productkey",
        "networkkey",
        "sshkey",
        "gpgkey",
        "pgpkey",
        "wpakey",
        // With "ü" written as "ue", see below.
        "netzwerkschluessel",
        "sicherheitsschluessel",
        "wiederherstellungsschluessel",
        "lizenzschluessel",
        "produktschluessel",
    ];
    let mut words = words_of(name);
    // "Password 2" and "PIN1" are called what they are called without it.
    for word in &mut words {
        let length = word
            .trim_end_matches(|sign: char| sign.is_ascii_digit())
            .len();
        word.truncate(length);
    }
    words.retain(|word| !word.is_empty());
    let Some(last) = words.last() else {
        return false;
    };
    // "TimeOtp-Period", "TOTP Settings": how the code is made, not from what.
    if ["settings", "period", "length", "algorithm", "counter"].contains(&last.as_str()) {
        return false;
    }
    let together = words.concat().replace('ü', "ue");
    // Somebody can be the "Key User", and "Auth Method" is a word to read. So
    // these have to be what it is about.
    ["key", "keys", "auth"].contains(&last.as_str())
        || words.iter().any(|word| {
            ANYWHERE.iter().any(|part| word.contains(part))
                || AT_THE_END.iter().any(|end| word.ends_with(end))
                || WHOLE.contains(&word.as_str())
                || word.starts_with("otp")
                || word.starts_with("totp")
        })
        || TOGETHER.iter().any(|part| together.contains(part))
}

/// The words of a name in small letters: "TimeOtp-Secret" has three.
fn words_of(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_small = false;
    for sign in name.chars() {
        if !sign.is_alphanumeric() || (after_small && sign.is_uppercase()) {
            words.push(String::new());
        }
        if sign.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(sign.to_lowercase());
        }
        after_small = sign.is_lowercase();
    }
    words.retain(|word| !word.is_empty());
    words
}

/// Whether a text holds the seed of a one-time code, or is one: the address
/// most programs write, Google Authenticator's export, Steam's and mOTP's
/// forms of it, or the bare seed in Base32.
fn is_a_seed(text: &str) -> bool {
    let small = text.to_lowercase();
    ["otpauth", "steam://", "motp://"]
        .iter()
        .any(|form| small.contains(form))
        || is_base32(text)
}

/// Whether a text reads like a seed in Base32: at least 16 of its signs, in
/// one piece or in groups of one size as they are shown for typing. Ordinary
/// words have the same letters, so in small letters it needs a digit inside or
/// the groups of four that seeds are shown in.
fn is_base32(text: &str) -> bool {
    let groups: Vec<&str> = text
        .trim()
        .trim_end_matches('=')
        .split([' ', '-'])
        .collect();
    let signs = || groups.iter().flat_map(|group| group.chars());
    let size = groups[0].len();
    let alike = groups
        .iter()
        .enumerate()
        .all(|(at, group)| group.len() == size || at + 1 == groups.len() && group.len() < size);
    let is_seed = |sign: char| sign.is_ascii_alphabetic() || ('2'..='7').contains(&sign);
    if signs().count() < 16 || !alike || size < 3 || !signs().all(is_seed) {
        return false;
    }
    let small = signs().any(|sign| sign.is_ascii_lowercase());
    let large = signs().any(|sign| sign.is_ascii_uppercase());
    let digit_inside = || {
        text.as_bytes()
            .windows(2)
            .any(|pair| pair[0].is_ascii_digit() && pair[1].is_ascii_alphabetic())
    };
    match (small, large) {
        (false, true) => true,
        (true, false) => groups.len() > 1 && size == 4 || digit_inside(),
        _ => false,
    }
}

/// Whether an `@` in a text may end a login: `https://nora:secret@host`,
/// `nora:secret@host`, `scott/tiger@db`. An address to write to has neither
/// a colon nor a slash in front of it.
fn carries_a_login(text: &str) -> bool {
    let Some((before, after)) = text.rsplit_once('@') else {
        return false;
    };
    let before = before.trim_start();
    let before = before.strip_prefix("mailto:").unwrap_or(before);
    let word = before.split_whitespace().next_back().unwrap_or_default();
    !after.trim().is_empty()
        && (before.contains("//")
            || word.contains(['/', '\\'])
            || word.to_lowercase().contains("%3a")
            || before
                .split(':')
                .skip(1)
                .any(|part| !part.starts_with(char::is_whitespace)))
}

/// Whether an address in a text carries a secret behind its host: a value
/// that is called one, `?token=...`, `?sig=...`, `/reset-password/8f3k2`, or a
/// long one that nobody made up by hand. `?lang=de` is none.
fn carries_a_token(text: &str) -> bool {
    /// What only the values in an address are called.
    const NAMES: [&str; 6] = ["code", "sig", "auth", "ticket", "jwt", "hmac"];
    let is_name = |name: &str| {
        names_a_secret(name)
            || words_of(name).iter().any(|word| {
                NAMES.contains(&word.as_str())
                    || word.contains("session")
                    || word.contains("signature")
            })
    };
    text.split_whitespace().any(|word| {
        // An address in the query of another one is escaped.
        let tail = word[authority(word).1..]
            .replace("%3D", "=")
            .replace("%3d", "=")
            .replace("%26", "&")
            .replace("%2F", "/")
            .replace("%2f", "/")
            .replace("%3F", "?")
            .replace("%3f", "?");
        let parts: Vec<&str> = tail
            .split(['/', '\\', '?', '#', '&', ';', ',', ':', '='])
            .collect();
        let said = |(at, _): (usize, &str)| {
            let value = tail[at + 1..].chars().next();
            value.is_some_and(|sign| !['&', ';', '#'].contains(&sign))
                && is_name(name_before(&tail, at))
        };
        parts
            .iter()
            .any(|part| is_random(part) || !part.contains('-') && is_base32(part))
            || tail.match_indices('=').any(said)
            || parts.windows(2).any(|pair| {
                is_name(pair[0]) && pair[1].contains(|sign: char| sign.is_ascii_digit())
            })
    })
}

/// Whether a part of an address is a long value from a machine: at least 16
/// signs that change again and again between letters and digits, or from small
/// letters to large ones. Words, numbers and years between dashes do not.
fn is_random(part: &str) -> bool {
    let count = part.chars().filter(|sign| sign.is_alphanumeric()).count();
    count >= 16 && changes(part) * 5 >= count
}

/// How often a text changes between letters and digits, or from small
/// letters to large ones.
fn changes(text: &str) -> usize {
    text.chars()
        .zip(text.chars().skip(1))
        .filter(|(one, next)| {
            one.is_alphabetic() && next.is_ascii_digit()
                || one.is_ascii_digit() && next.is_alphabetic()
                || one.is_lowercase() && next.is_uppercase()
        })
        .count()
}

/// Whether a token stands in a text by itself, in no address: `ghp_...`, a
/// long number in hex, or what a program sends as `Bearer ...`.
fn has_a_token(text: &str) -> bool {
    let words: Vec<&str> = text
        .split(|sign: char| sign.is_whitespace() || "\"',;()<>".contains(sign))
        .filter(|word| !word.is_empty())
        .collect();
    let is_sent = |pair: &[&str]| {
        let signs: Vec<char> = pair[1].chars().collect();
        ["bearer", "basic"].contains(&pair[0].trim_end_matches(':').to_lowercase().as_str())
            && signs.len() >= 8
            && (signs
                .iter()
                .any(|sign| sign.is_ascii_digit() || *sign == '=')
                || signs
                    .windows(2)
                    .any(|two| two[0].is_lowercase() && two[1].is_uppercase()))
    };
    // What comes after the host of an address is `carries_a_token`'s.
    words
        .iter()
        .any(|word| !word.contains("://") && is_a_token(word))
        || words.windows(2).any(is_sent)
}

/// Whether a word is a token beyond what a name looks like. Names have
/// letters and digits in them too, "win2019dc01ffm02" and "SapNhpProdServer2",
/// so a word in one piece has to be longer than those or change more often
/// than they do. What is written like a host is one, whatever its parts look
/// like.
fn is_a_token(word: &str) -> bool {
    /// How the tokens of GitHub, GitLab, Stripe, OpenAI, Anthropic, Slack and
    /// Google begin, and every JWT.
    const BEGINS: [&str; 17] = [
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "glpat-",
        "sk_live_",
        "sk_test_",
        "rk_live_",
        "whsec_",
        "sk-proj-",
        "sk-ant-",
        "xoxb-",
        "xoxp-",
        "xapp-",
        "AIzaSy",
        "eyJ",
    ];
    // It may stand at the end of a sentence.
    let word = word.trim_end_matches(['.', ':', '!', '?']);
    if word.len() < 16 {
        return false;
    }
    if BEGINS.iter().any(|begins| word.starts_with(begins)) || is_a_uuid(word) {
        return true;
    }
    if is_written_like_a_host(word) {
        return false;
    }
    // Base64 has two signs more, which part folders as well, or words in the
    // form for addresses. In a path most of the letters are words, and a name
    // out of many short parts changes less often than a token.
    let in_base64 = |sign: char| sign.is_ascii_alphanumeric() || "+/=-_".contains(sign);
    let has = |is: fn(&char) -> bool| word.chars().any(|sign| is(&sign));
    let mixed =
        has(char::is_ascii_digit) && has(char::is_ascii_lowercase) && has(char::is_ascii_uppercase);
    let is_a_name = word.contains(['-', '_']) && changes(word) * 4 < word.len();
    if word.len() >= 32 && mixed && word.chars().all(in_base64) && is_random(word) && !is_a_name {
        return true;
    }
    let groups: Vec<&str> = word.split('-').collect();
    let is_a_license = groups.len() >= 4
        && groups[0].len() >= 4
        && groups.iter().all(|group| group.len() == groups[0].len())
        && is_random(word);
    is_a_license
        || word
            .split(|sign: char| !sign.is_alphanumeric())
            .any(|piece| {
                is_random(piece) && (piece.len() >= 24 || changes(piece) * 3 >= piece.len())
            })
}

/// Whether a word is a host with a dot in it, with or without a port: the
/// signs that hosts have, and at the end letters of one size, as in `com`.
fn is_written_like_a_host(word: &str) -> bool {
    let host = match word.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|digit| digit.is_ascii_digit()) => host,
        _ => word,
    };
    host.rsplit_once('.').is_some_and(|(before, last)| {
        let of_a_host = |sign: u8| sign.is_ascii_alphanumeric() || b"-.".contains(&sign);
        before.bytes().all(of_a_host)
            && last.len() >= 2
            && (last.bytes().all(|sign| sign.is_ascii_lowercase())
                || last.bytes().all(|sign| sign.is_ascii_uppercase()))
    })
}

/// Whether a word is written like `8f14e45f-ceea-467a-9575-1c2b4e6d7f80`.
fn is_a_uuid(word: &str) -> bool {
    let groups = word.split('-').map(str::len);
    groups.eq([8, 4, 4, 4, 12])
        && word
            .chars()
            .all(|sign| sign == '-' || sign.is_ascii_hexdigit())
}

/// Whether a text names a secret and says it: `password=secret`,
/// `Password: secret`, `key=...&step=30`, or a private key.
fn names_its_secret(text: &str) -> bool {
    // Something is said after every sign but the ones at the end.
    let said = text.trim_end();
    text.to_lowercase().contains("private key")
        || said
            .match_indices(['=', ':'])
            .any(|(at, _)| at + 1 < said.len() && names_a_secret(name_before(text, at)))
}

/// The name in front of the sign at `at`: "Password" of `Password = secret`.
fn name_before(text: &str, at: usize) -> &str {
    let before = text[..at].trim_end_matches([' ', '"', '\'']);
    let is_name = |sign: char| sign.is_alphanumeric() || "-_.".contains(sign);
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, sign)| is_name(*sign))
        .last()
        .map_or(before.len(), |(start, _)| start);
    &before[start..]
}

/// Whether a text is a command with a password in it: `-pw secret`,
/// `--password secret`, `-psecret`, `/p:secret`, `-u nora:secret`.
fn is_a_command_with_a_password(text: &str) -> bool {
    let mut words = text.split_whitespace().peekable();
    while let Some(word) = words.next() {
        let next = words.peek().copied().unwrap_or_default();
        let small = word.to_lowercase();
        let name = small.trim_start_matches(['-', '/']);
        let is_option = small.starts_with('-') && !name.is_empty();
        let gives_password = is_option
            && (names_a_secret(name) || !small.starts_with("--") && name.starts_with('p'))
            && (!next.is_empty() || name.len() > 2);
        let gives_login = is_option && ["u", "user"].contains(&name) && next.contains(':');
        if gives_password || gives_login || small.starts_with("/p:") {
            return true;
        }
    }
    false
}

/// Whether a text is a route through SAProuters that gives one of them its
/// password: `/H/host/S/3299/W/secret/H/host`, in older ones `/P/secret`.
fn is_a_route_with_a_password(text: &str) -> bool {
    let small = text.to_lowercase();
    small.contains("/h/") && ["/w/", "/p/"].iter().any(|part| small.contains(part))
}

/// The scheme of an address, `ssh` or `https`, in lower case.
pub(super) fn scheme(url: &str) -> Option<String> {
    let (scheme, _) = start_of(url).trim().split_once("://")?;
    Some(scheme.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lose_control_characters_and_direction_marks() {
        assert_eq!(name("  NHP\u{0007} \u{202E}100\u{2069} "), "NHP 100");
        assert_eq!(some_name(" \u{200F}\n "), None);
        let long = "x".repeat(LONGEST + 1);
        assert_eq!(name(&long).chars().count(), LONGEST + 1);
        assert!(name(&long).ends_with('\u{2026}'));
        let fits = "ü".repeat(LONGEST);
        assert_eq!(name(&fits), fits, "a long name stays whole");
    }

    /// A small file can hold a text of a hundred million letters. Every name is
    /// read again with every change of the vault.
    #[test]
    fn of_a_very_long_text_only_the_start_is_read() {
        let blanks = " ".repeat(20_000);
        assert_eq!(name(&format!("NHP{blanks}100")), "NHP\u{2026}");
        assert_eq!(name(&format!("{blanks}NHP")), "\u{2026}");
        let line = "Wartung sonntags. ";
        let note = notes(&line.repeat(1_000_000)).expect("a note");
        assert!(note.starts_with(line) && note.ends_with('\u{2026}'));
        assert!(note.len() < 101_000, "{} bytes", note.len());
    }

    /// Somebody copied the address with what stood before it.
    #[test]
    fn a_password_behind_a_space_never_shows() {
        for sign in [
            " ", "\t", "\n", "\u{a0}", "\u{200b}", "\u{feff}", "\u{7}", "\u{2066}",
        ] {
            for front in [sign.to_string(), sign.repeat(12_000)] {
                for address_of in [
                    "https://ida:geheim@nas.example/x",
                    "//ida:geheim@nas.example",
                ] {
                    let shown = address(&format!("{front}{address_of}"));
                    let shown = shown.unwrap_or_default();
                    assert!(
                        ["", "nas.example"].contains(&&*shown),
                        "{sign:?}: {shown:?}"
                    );
                }
            }
        }
    }

    /// Whether a value is a secret nobody can say of a part of it, so one that
    /// is too long to look at is hidden.
    #[test]
    fn what_is_too_long_to_look_at_is_hidden() {
        let words = "Raum 417 ".repeat(20_000);
        assert!(!holds_a_secret("Ort", &words[..90_000]));
        assert!(holds_a_secret("Ort", &words));
        assert!(holds_a_secret(&words, "Raum 417"));
        assert!(holds_a_secret(KEY_HOST, &words), "a field of a system too");
    }

    /// What nobody has looked at can be another host, and so can what is
    /// behind a tab.
    #[test]
    fn an_address_nobody_can_read_whole_is_not_shown() {
        let path = "of/".repeat(4_000);
        assert_eq!(address(&format!("https://nas.example/{path}")), None);
        assert_eq!(
            address(&format!("https://nas.example/{}", &path[..9_000])).as_deref(),
            Some("nas.example")
        );
        for url in [
            "https://nas.example\t.evil.example/",
            "https://nas.example/of\n/",
            "nas.example\r\n.evil.example",
        ] {
            assert_eq!(address(url), None, "{url:?}");
        }
        assert_eq!(address("nas.example\n").as_deref(), Some("nas.example"));
    }

    /// Ten times the signs take ten times as long, and not a hundred times: the
    /// text is gone through once, not once for each sign in it.
    #[test]
    fn many_signs_that_could_name_a_secret_take_no_time() {
        for sign in ["=", "a=", ":", " =", "/x=y"] {
            let best_of_five = |length: usize| {
                let many = sign.repeat(length / sign.len());
                let value = format!("{}{}", &many[..length / 2], " ".repeat(length / 2));
                let address = format!("https://nas.example/?{many}");
                let ask = || {
                    let start = std::time::Instant::now();
                    holds_a_secret("Ort", &value);
                    holds_a_secret("Ort", &address);
                    start.elapsed()
                };
                (0..5).map(|_| ask()).min().expect("five rounds")
            };
            let (long, longer) = (best_of_five(9_000), best_of_five(90_000));
            assert!(longer < 40 * long, "{sign}: {longer:?} after {long:?}");
        }
    }

    #[test]
    fn notes_are_cleaned_like_names_and_never_cut() {
        let line = "Wartung sonntags von 2 bis 6 Uhr. ".repeat(40);
        let note = format!("\r\n\n{line}\r\n\n\tEnde\u{202E}\u{0000}\n\n");
        assert_eq!(
            notes(&note).as_deref(),
            Some(format!("{}\n\n Ende", line.trim_end()).as_str())
        );
        assert_eq!(notes(" \n\t\n"), None);
        assert_eq!(notes(""), None);
    }

    #[test]
    fn an_address_shows_its_host_and_nothing_else() {
        for (url, shown) in [
            (
                "https://n.weiss:geheim@service.brenner.example/start?a=1",
                "service.brenner.example",
            ),
            ("service.brenner.example/start", "service.brenner.example"),
            ("nora@service.brenner.example", "service.brenner.example"),
            ("https://nhp.example:8443/", "nhp.example:8443"),
            ("https://[2001:db8::1]:8443/", "[2001:db8::1]:8443"),
            ("ssh://root:geheim@mw-db02:22", "ssh://mw-db02:22"),
            ("rdp://br-app01", "rdp://br-app01"),
            ("https://nora:ge:he@im@host.example/", "host.example"),
            ("ssh://host.example/srv?key=geheim#x", "ssh://host.example"),
            ("smb://files.example/share;pw=geheim", "smb://files.example"),
            ("https://video.example/@nora", "video.example"),
            ("social.example/@nora/4711", "social.example"),
            // The number may be a PIN and no port.
            ("sap.example:8000/start?pw=geheim", "sap.example"),
            ("nora:4711", "nora"),
            ("https:\\\\portal.example\\team", "portal.example"),
            ("https:\\\\nora:geheim@host.example\\x", "host.example"),
        ] {
            assert_eq!(address(url).as_deref(), Some(shown), "{url}");
        }
    }

    proptest::proptest! {
        /// The page names the host the browser goes to, whichever way
        /// somebody typed the slashes.
        #[test]
        fn a_website_opens_at_the_host_the_page_shows(
            scheme in proptest::sample::select(vec![
                "", "https://", "http:\\\\", "HTTPS:\\/", "https:/", "https:", "https:\\\\\\", "smb://", "\\\\",
            ]),
            rest in "[a-c.:@/\\\\?#0-3]{0,12}",
            more in proptest::sample::select(vec!["", "", "\t@b.c", "\n.c", "long"]),
        ) {
            let more = more.replace("long", &"/a".repeat(5_000));
            let url = format!("{scheme}{rest}{more}");
            let opens = crate::ui::vm::panel::web_url(&url);
            let shown = address(&url);
            // In front of an address a tab is left out.
            let is_whole = more.is_empty() || scheme.is_empty() && rest.is_empty();
            proptest::prop_assert!(is_whole || shown.is_none() && opens.is_none());
            if let (Some(shown), Some(opens)) = (shown, opens) {
                proptest::prop_assert!(web_address::tests::host_by_the_rfc(&opens).is_some());
                let authority = opens.split(['/', '?', '#']).nth(2).unwrap_or_default();
                let host = authority.rsplit('@').next().unwrap_or_default();
                proptest::prop_assert_eq!(&*shown, host, "{}", url);
            }
        }
    }

    /// A password with a `/`, `?` or `#` that nobody escaped ends the host
    /// part for every parser, and its first characters look like a port. And
    /// not every text in the place of an address is one.
    #[test]
    fn an_address_without_a_certain_host_is_not_shown_at_all() {
        for url in [
            "  ",
            "https://nora:ge/heim@host.example",
            "https://nora:ge#heim@host.example",
            "https://nora:ge?heim@host.example",
            "https://nora:12/geheim@host.example",
            "https://nora:12\\geheim@host.example",
            "https://nora:/geheim@host.example",
            "https://nora:ge@he.im/geheim@host.example",
            "https://nora@firma.example:ge/heim@host.example",
            "https://nora@firma.example:12/geheim@host.example",
            "https://n.weiss:ge/heim@host.example",
            "https://geheim/geheim@host.example",
            "https://nas.example:5001/of/nora@example.org",
            "https://nas.example/of/nora@example.org",
            "https://nora/@host.example",
            "https://nora:12/@host.example",
            "https://nora@firma.example/@host.example",
            "https://nas.example/@nora/geheim@host.example",
            "ssh://root:ge/heim@host.example",
            "nora:ge/heim@host.example",
            "nora:ge//heim@host.example",
            "//nora:ge/heim@host.example",
            "nora:geheim@host.example",
            "nora:4711@host.example",
            "https://n.weiss:geheim@:bad",
            "otpauth://totp/x?secret=GEHEIM",
            "jdbc:mysql://db.example/shop?password=geheim",
            "Server=db.example;Password=geheim",
            "sqlserver://db.example;password=geheim",
            "cmd://putty.exe -ssh root@mw-db02 -pw geheim",
            "file:///Users/nora/geheim.txt",
            "https://{S:HOST}/start",
        ] {
            assert_eq!(address(url), None, "{url}");
        }
    }
}
