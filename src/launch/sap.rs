//! SAP GUI launcher backend (macOS).
//!
//! Composes a `.sapc` file with the connection string + login params,
//! then asks Launch Services to open it via `open <path>`. SAP GUI
//! for Mac registers itself as the handler for that extension, picks
//! up the params, and lands the user in a logged-in session.
//!
//! ## Field model - decomposed
//!
//! Connection metadata lives across separate custom-field keys
//! instead of one opaque connection string. Mirrors how SAP GUI
//! presents these in its own logon dialog and lets the user fill
//! them out without thinking in `/H/host/S/instance` terms:
//!
//! - `SAP_HOST`     - application server (e.g. `sap.example.com`)
//! - `SAP_INSTANCE` - 2-digit system number (e.g. `00`). The launcher
//!   prefixes `32` to get the dispatcher port (`3200`). 4-digit values
//!   (e.g. `3200`) and non-numeric values pass through unchanged for
//!   non-standard setups.
//! - `SAP_LANG`     - logon language (e.g. `DE`)
//! - `SAP_CLIENT`   - SAP client / mandant (e.g. `100`). Written as the
//!   `clnt` parameter, the name SAP GUI for Java reads; numeric values
//!   shorter than three digits are zero-padded (`1` → `001`).
//! - `SAP_USER`     - *optional* username override; falls back to
//!   the entry's standard Username field. Only useful when the
//!   primary identity on the entry differs from the SAP user (e.g.
//!   email-based sign-in elsewhere, technical SAP service account
//!   here).
//! - `SAP_EXPERT`   - *optional* opt-out for `expert=true`; absent
//!   or any non-falsy value leaves it on.
//!
//! The launcher composes `/H/SAP_HOST/S/SAP_INSTANCE` itself, so the
//! user never has to type slashes or remember the prefix.
//!
//! ## Wire format
//!
//! `.sapc` body is **literal** `&`-separated key=value pairs - SAP
//! GUI does NOT URL-decode. Encoding `/` to `%2F` was the bug behind
//! "No valid host specification for connection" - SAP GUI couldn't
//! parse the conn string and fell back to picking text from the
//! file path. We now write characters as-is.
//!
//! The parameter names are the ones SAP GUI for Java reads (`conn`, `user`,
//! `pass`, `lang`, `clnt`, `expert`). Anything else lands in its list of
//! ignored parameters without a word: `client=` used to be written here, so
//! every launch logged on to the system's default client instead of the one
//! in the entry.
//!
//! The format has no escaping, so a value containing `&`, `=` or a line
//! break cannot be written as it is. `render_sapc_body` refuses such a value
//! with `UnsupportedCharacter` instead of writing a body that means
//! something else.
//!
//! SAP documents `user`, `clnt` and `lang` as what is filled in on the logon
//! screen, and knows no way to write `&` (SAP GUI for the Java Environment,
//! 7.80, "Connection Parameters"). So a password with such a sign can stay out
//! of the file: SAP GUI then shows that screen, and somebody pastes it there
//! ([`Password::AskedThere`]).
//!
//! ## What is read
//!
//! The row of an entry, the question before a production system and the launch
//! read its fields with the same functions ([`crate::domain::field`] and
//! [`crate::domain::said`]), which look at the start of a value. A value that
//! goes on behind that is not guessed at: `Logon::read` refuses it with
//! `TooLong`. The fields that only say whether it is a production system count
//! too, since nobody would be asked.
//!
//! ## Process-list defence
//!
//! We pass **only** the file path to `open`, never the password as
//! an argument. The password reaches SAP GUI through the file (mode
//! 0600 in our 0700 tempdir).

use crate::domain::{CustomField, VaultEntry, field, said, whole};

use super::{LaunchContext, LaunchError, LaunchHandle, Launcher, Password, TempLaunchFile};

/// Reserved custom-field keys. Conventional naming, no namespacing -
/// KeePassXC's "Additional attributes" UI shows them verbatim, so the
/// user can pick the same convention there.
pub const KEY_HOST: &str = "SAP_HOST";
pub const KEY_INSTANCE: &str = "SAP_INSTANCE";
pub const KEY_USER: &str = "SAP_USER";
pub const KEY_LANG: &str = "SAP_LANG";
pub const KEY_CLIENT: &str = "SAP_CLIENT";
/// Optional flag - accepts "false" / "0" / "no" (case-insensitive) to
/// turn off `expert=true` in the .sapc body. Default is on, matching
/// the behaviour the user requested in the example payload.
pub const KEY_EXPERT: &str = "SAP_EXPERT";

/// The three-character system ID, e.g. `NHP`. Like the role it is not in the
/// launch file. Both say whether this is a production system, which somebody
/// is asked about before the launch.
pub const KEY_SID: &str = "SAP_SID";
/// `DEV`, `QAS`, `PRD` or `SBX`, in any case. Overrides the role the last
/// letter of the SID suggests.
pub const KEY_ROLE: &str = "SAP_ROLE";

pub static SAP_GUI_MAC: SapGuiMacLauncher = SapGuiMacLauncher;

pub struct SapGuiMacLauncher;

impl Launcher for SapGuiMacLauncher {
    fn supports(&self, entry: &VaultEntry) -> bool {
        // Both HOST and INSTANCE are needed to compose a working
        // conn string. Either alone is meaningless - surface the
        // launcher only when both are present and non-empty.
        [KEY_HOST, KEY_INSTANCE].iter().all(|key| {
            let field = field(&entry.custom_fields, key);
            field.is_some_and(|field| said(&field.value).is_some())
        })
    }

    fn launch(&self, ctx: LaunchContext<'_>) -> Result<LaunchHandle, LaunchError> {
        let logon = Logon::read(ctx.entry)?;
        let body = logon.launch_file(ctx.password)?;
        let temp_file = TempLaunchFile::create("sapc", body.as_bytes())?;

        // We don't `.wait()` - `open` returns as soon as Launch Services
        // hands the file to SAP GUI, which then spends a couple of
        // seconds parsing it and connecting. `app::services::launches`
        // keeps the file until the cleanup time from the settings is over,
        // so SAP GUI has time to read it.
        open(temp_file.path())?;

        Ok(LaunchHandle {
            temp_file: Some(temp_file),
            launcher_id: "sap-gui",
        })
    }
}

/// Why `launch` would not write the file, whatever the password is: whoever
/// asks before a sign-in does not have that.
pub(crate) fn refusal(entry: &VaultEntry) -> Option<LaunchError> {
    let file = Logon::read(entry).and_then(|logon| logon.launch_file(Password::AskedThere));
    file.err()
}

/// Absolute path and a scrubbed environment: this hands a file holding a
/// cleartext password to a child process, and resolving `open` through an
/// inherited `$PATH` would let a shim placed anywhere on it receive that path
/// instead of Launch Services.
#[cfg(not(test))]
fn open(launch_file: &std::path::Path) -> std::io::Result<()> {
    std::process::Command::new("/usr/bin/open")
        .arg(launch_file)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", std::env::var_os("HOME").unwrap_or_default())
        .spawn()
        .map(drop)
}

/// Unit tests never start SAP GUI, whichever way they get here.
#[cfg(test)]
fn open(_: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::Error::other("a unit test starts no other program"))
}

/// What the launch file of an entry says besides the password. The question
/// before a production system reads it here too, so what somebody says yes to
/// is what the launch does.
pub(crate) struct Logon {
    pub host: String,
    /// The dispatcher's port, see [`resolve_instance_port`].
    pub port: String,
    /// Empty when the entry names none.
    pub client: String,
    pub user: String,
    lang: String,
    expert: bool,
}

impl Logon {
    pub fn read(entry: &VaultEntry) -> Result<Self, LaunchError> {
        // These say whether somebody is asked first.
        uncut(&entry.title, "title")?;
        for key in [KEY_SID, KEY_ROLE] {
            value(entry, key)?;
        }
        let host = value(entry, KEY_HOST)?;
        let instance = value(entry, KEY_INSTANCE)?;
        Ok(Self {
            client: client_of(entry)?,
            user: user_of(entry)?.to_string(),
            lang: value(entry, KEY_LANG)?.unwrap_or_default().to_string(),
            expert: value(entry, KEY_EXPERT)?.is_none_or(leaves_expert_on),
            host: host.ok_or(LaunchError::MissingField(KEY_HOST))?.to_string(),
            port: instance
                .map(resolve_instance_port)
                .ok_or(LaunchError::MissingField(KEY_INSTANCE))?,
        })
    }

    pub fn launch_file(&self, password: Password<'_>) -> Result<String, LaunchError> {
        let password = match password {
            Password::Missing => return Err(LaunchError::NoPassword),
            Password::Handed(password) => Some(password),
            Password::AskedThere => None,
        };
        let Self {
            host,
            port,
            client,
            user,
            lang,
            expert,
        } = self;
        render_sapc_body(host, port, user, lang, client, password, *expert)
    }
}

/// The client a launch signs in to, or nothing: SAP GUI asks for one then, or
/// takes its own.
pub(crate) fn client_of(entry: &VaultEntry) -> Result<String, LaunchError> {
    let client = value(entry, KEY_CLIENT)?;
    Ok(client.map(normalize_client).unwrap_or_default())
}

/// Who a launch signs in as: `SAP_USER`, or the entry's user name when that
/// field says nothing.
pub(crate) fn user_of(entry: &VaultEntry) -> Result<&str, LaunchError> {
    match value(entry, KEY_USER)? {
        Some(user) => Ok(user),
        None => uncut(&entry.username, KEY_USER),
    }
}

/// The field [`user_of`] reads, unless it goes on to the entry's user name. The
/// main window looks here too, so it names nobody else as the one who signs in.
pub(crate) fn user_field(entry: &VaultEntry) -> Option<&CustomField> {
    let field = field(&entry.custom_fields, KEY_USER)?;
    let says_nothing = whole(&field.value).is_some_and(|value| said(value).is_none());
    (!says_nothing).then_some(field)
}

/// What the field `key` says, `None` when it says nothing.
fn value<'a>(entry: &'a VaultEntry, key: &'static str) -> Result<Option<&'a str>, LaunchError> {
    match field(&entry.custom_fields, key) {
        Some(field) => uncut(&field.value, key).map(said),
        None => Ok(None),
    }
}

/// `text`, if the row and the question before a launch read all of it as well.
fn uncut<'a>(text: &'a str, field: &'static str) -> Result<&'a str, LaunchError> {
    whole(text).ok_or(LaunchError::TooLong { field })
}

/// Translate a `SAP_INSTANCE` field value to the dispatcher port that
/// goes into `S/<port>` in the conn string.
///
/// SAP's standard convention: dispatcher port = `32 + <2-digit system
/// number>`. So for system 00 the port is 3200, for 01 it's 3201, etc.
/// The user shouldn't have to type the constant `32` every time -
/// they think in terms of the system number their SAP admin gave them.
///
/// Heuristic, in order:
/// - Exactly two ASCII digits (e.g. `"00"`, `"42"`) → prefix `32` →
///   `"3200"`, `"3242"`. Covers the 99% case.
/// - Four ASCII digits (e.g. `"3200"`) → use as-is. Lets users who
///   already stored full ports keep working, and supports non-standard
///   ports (message server `36xx`, gateway `33xx`, etc.).
/// - Anything else → use as-is. Defensive: if someone has an exotic
///   value we don't recognise, don't silently reshape it. Worst case
///   the launch fails with a clear SAP-side error rather than us
///   producing a wrong port behind their back.
fn resolve_instance_port(raw: &str) -> String {
    let is_all_digits = !raw.is_empty() && raw.chars().all(|c| c.is_ascii_digit());
    match raw.len() {
        2 if is_all_digits => format!("32{raw}"),
        _ => raw.to_string(),
    }
}

/// SAP clients are three digits, and SAP GUI compares them as text: `1`
/// is not client `001`. Numeric values shorter than three digits get their
/// leading zeros back (a spreadsheet or a hand-typed field often drops
/// them); anything else passes through for SAP GUI to judge. The entry
/// kinds read `SAP_CLIENT` through it too, so a row, the search and the
/// quick access bar name the client the launch writes.
pub(crate) fn normalize_client(raw: &str) -> String {
    if !raw.is_empty() && raw.len() < 3 && raw.chars().all(|c| c.is_ascii_digit()) {
        format!("{raw:0>3}")
    } else {
        raw.to_string()
    }
}

/// `SAP_EXPERT` is opt-OUT: explicit "false" / "0" / "no" turns it
/// off, anything else (including the field being absent) leaves it
/// on. The user's reference payload had `expert=true`; we keep that
/// as the default rather than silently changing behaviour.
fn leaves_expert_on(value: &str) -> bool {
    !matches!(
        value.to_ascii_lowercase().as_str(),
        "false" | "0" | "no" | "off"
    )
}

/// Whether the launch file can carry this value. It has no escaping, see the
/// module docs.
pub(crate) fn fits_launch_file(value: &str) -> bool {
    !value.contains(['&', '=', '\r', '\n'])
}

/// Render the `.sapc` body. **No URL-encoding** - see module docs for
/// the bug that taught us this. SAP GUI parses literal `&`-separated
/// `key=value` pairs and would otherwise read `%2F` as a literal
/// percent-2-F instead of `/`, breaking the host parser entirely.
pub(crate) fn render_sapc_body(
    host: &str,
    instance: &str,
    user: &str,
    lang: &str,
    client: &str,
    password: Option<&str>,
    expert: bool,
) -> Result<String, LaunchError> {
    // SAP GUI reads this file literally: there is no escaping and no
    // URL-decoding. A `&` or `=` inside a value therefore ends that value and
    // starts a new parameter, so a host or user field could rewrite `pass=`,
    // and a password containing `&` was silently truncated at it and the user
    // logged in with the wrong credential. Refuse rather than emit a body that
    // does not mean what the entry says.
    for (field, value) in [
        ("SAP_HOST", host),
        ("SAP_INSTANCE", instance),
        ("SAP_USER", user),
        ("SAP_LANG", lang),
        ("SAP_CLIENT", client),
        ("password", password.unwrap_or_default()),
    ] {
        if !fits_launch_file(value) {
            return Err(LaunchError::UnsupportedCharacter { field });
        }
    }

    let mut body = format!("conn=/H/{host}/S/{instance}");
    if !user.is_empty() {
        body.push_str("&user=");
        body.push_str(user);
    }
    if !lang.is_empty() {
        body.push_str("&lang=");
        body.push_str(lang);
    }
    if !client.is_empty() {
        // `clnt`, not `client`: SAP GUI for Java ignores unknown parameters
        // silently and logs on to the default client instead.
        body.push_str("&clnt=");
        body.push_str(client);
    }
    // An empty one would be a password too, and a failed sign-in with it.
    if let Some(password) = password {
        body.push_str("&pass=");
        body.push_str(password);
    }
    if expert {
        body.push_str("&expert=true");
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::LaunchTarget;

    fn cf(key: &str, value: &str) -> CustomField {
        CustomField {
            key: key.into(),
            value: value.into(),
            protected: false,
        }
    }

    /// The launch file of an entry with this field.
    fn signs_in_with(field: CustomField) -> String {
        let entry = VaultEntry {
            username: "primary-name".into(),
            custom_fields: vec![cf(KEY_HOST, "h"), cf(KEY_INSTANCE, "00"), field],
            ..VaultEntry::default()
        };
        let logon = Logon::read(&entry).expect("a system");
        logon.launch_file(Password::Handed("p")).expect("a file")
    }

    /// The body must be **literal** - SAP GUI doesn't URL-decode, so
    /// any percent-encoding leaks straight into the connection
    /// string. Pre-fix this test asserted percent-encoded slashes;
    /// that's exactly what broke "Open in SAP GUI" in the field
    /// ("Connection failed: No valid host specification for
    /// connection: tmp" - SAP GUI couldn't parse and fell back to
    /// reading text from the file path).
    #[test]
    fn render_sapc_body_writes_literal_chars() {
        let body = render_sapc_body(
            "sap.example.com",
            "3200",
            "alice",
            "DE",
            "100",
            Some("hunter2"),
            true,
        )
        .expect("body");

        // Slashes must be literal - the parser keys off /H/ and /S/.
        assert!(
            body.starts_with("conn=/H/sap.example.com/S/3200"),
            "conn segment must be literal, got: {body}"
        );
        // Each known param appears exactly once with no encoding.
        assert!(body.contains("&user=alice"));
        assert!(body.contains("&lang=DE"));
        assert!(body.contains("&clnt=100"));
        assert!(body.contains("&pass=hunter2"));
        assert!(body.contains("&expert=true"));
        // No percent-encoded leftover from a prior implementation.
        assert!(!body.contains('%'), "no percent escapes allowed: {body}");
    }

    /// Special characters in passwords must pass through verbatim -
    /// the user's reference payload contained `^$%*` in the password
    /// and worked because SAP GUI takes it literally.
    #[test]
    fn render_sapc_body_passes_special_password_chars_through() {
        let body = render_sapc_body(
            "host",
            "00",
            "u",
            "EN",
            "",
            Some("Ss^i4Kcw$FeLtzS^HLET33smA%^ywi*"),
            true,
        )
        .expect("body");
        assert!(
            body.contains("&pass=Ss^i4Kcw$FeLtzS^HLET33smA%^ywi*"),
            "password chars must survive: {body}"
        );
    }

    /// Empty optional params (lang, client) are dropped from the
    /// body rather than being written as `&lang=`. Some SAP versions
    /// treat an empty value differently from an absent param.
    #[test]
    fn render_sapc_body_omits_empty_optional_params() {
        let body = render_sapc_body("host", "00", "u", "", "", Some("p"), true).expect("body");
        assert!(!body.contains("lang="));
        assert!(!body.contains("clnt="));
        // user + pass + expert still present.
        assert!(body.contains("&user=u"));
        assert!(body.contains("&pass=p"));
        assert!(body.contains("&expert=true"));
    }

    /// SAP GUI for Java knows the client as `clnt`. `client=` is not one of
    /// its parameters and was dropped without a word, so every launch landed
    /// in the system's default client.
    #[test]
    fn client_is_written_under_the_name_sap_gui_reads() {
        let body = render_sapc_body("h", "00", "u", "DE", "200", Some("p"), false).expect("body");
        assert!(
            body.contains("&clnt=200"),
            "client must travel as clnt: {body}"
        );
        assert!(!body.contains("client="), "no unknown parameter: {body}");
    }

    #[test]
    fn short_numeric_clients_get_their_leading_zeros_back() {
        assert_eq!(normalize_client("1"), "001");
        assert_eq!(normalize_client("10"), "010");
        assert_eq!(normalize_client("100"), "100");
        assert_eq!(normalize_client("001"), "001");
        assert_eq!(normalize_client(""), "");
        assert_eq!(normalize_client("X1"), "X1");
    }

    /// Without an explicit `SAP_EXPERT=false`, `expert=true` is on -
    /// matches the user's reference payload.
    #[test]
    fn expert_defaults_on_when_field_absent() {
        let body = render_sapc_body("host", "00", "u", "DE", "100", Some("p"), true).expect("body");
        assert!(body.contains("&expert=true"));
    }

    /// Explicit opt-out via `SAP_EXPERT=false` removes the param.
    #[test]
    fn expert_can_be_disabled_via_field() {
        assert!(!leaves_expert_on("false"));
        assert!(!leaves_expert_on("0"));
        assert!(!leaves_expert_on("No"));
        assert!(leaves_expert_on("yes"));
        // Junk value falls through to default-on rather than silently
        // disabling - better to surface "looks fine to me" than to
        // turn off a flag the user had a reason to set.
        assert!(leaves_expert_on("maybe"));
        assert!(signs_in_with(cf(KEY_LANG, "DE")).ends_with("&expert=true"));
        assert!(!signs_in_with(cf(KEY_EXPERT, " off ")).contains("expert"));
    }

    /// Detection: both SAP_HOST AND SAP_INSTANCE must be present
    /// (and non-empty). Either alone is unactionable - we can't
    /// compose `/H/host/S/instance` without both halves.
    #[test]
    fn supports_requires_host_and_instance() {
        let mut entry = VaultEntry::default();
        assert!(!SAP_GUI_MAC.supports(&entry), "no fields → not supported");

        entry.custom_fields.push(cf(KEY_HOST, "host.example"));
        assert!(
            !SAP_GUI_MAC.supports(&entry),
            "host alone → not supported (no instance)"
        );

        entry.custom_fields.push(cf(KEY_INSTANCE, "3200"));
        assert!(SAP_GUI_MAC.supports(&entry), "host + instance → supported");
    }

    /// Whitespace-only fields don't count as set - the editor leaves
    /// blank rows around for the "+" button to fill, and we don't
    /// want those tripping the launcher detection.
    #[test]
    fn supports_rejects_whitespace_only_fields() {
        let mut entry = VaultEntry::default();
        entry.custom_fields.push(cf(KEY_HOST, "   "));
        entry.custom_fields.push(cf(KEY_INSTANCE, "3200"));
        assert!(
            !SAP_GUI_MAC.supports(&entry),
            "whitespace host should not count"
        );
    }

    /// `SAP_USER` overrides the standard Username field. Lets users
    /// keep a "service account" username separate from the entry's
    /// primary identity (e.g. shared SAP technical user vs. the
    /// employee's email used elsewhere). The Quick-Add template
    /// doesn't include this row - most users want the standard
    /// SAP GUI reads this file literally, with no escaping and no
    /// URL-decoding. A `&` or `=` inside a value ends that value and starts a
    /// new parameter, so a host or user field could rewrite `pass=` and take
    /// the password with it. Refusing is the only honest outcome.
    #[test]
    fn a_value_that_could_rewrite_the_connection_is_refused() {
        for (field, host, user, password) in [
            ("SAP_HOST", "evil&pass=stolen", "u", "p"),
            ("SAP_USER", "h", "evil&pass=stolen", "p"),
            ("SAP_USER", "h", "has=equals", "p"),
            ("SAP_HOST", "line\nbreak", "u", "p"),
        ] {
            let error = render_sapc_body(host, "00", user, "", "", Some(password), false)
                .expect_err("a value that changes the connection must not be written");
            assert!(
                matches!(error, LaunchError::UnsupportedCharacter { field: named } if named == field),
                "{host}/{user} should name {field}, got {error:?}"
            );
        }
    }

    /// The main window names the field before anybody presses the button. It
    /// has to be the one that a launch refuses.
    #[test]
    fn the_field_is_named_before_a_launch_refuses_it() {
        let whole = |username: &str, changed: &str, value: &str| {
            let mut fields = vec![
                cf(KEY_HOST, "nhp.example\n"),
                cf(KEY_INSTANCE, "00"),
                cf(KEY_LANG, " DE "),
                cf(KEY_CLIENT, "100"),
            ];
            fields.retain(|field| field.key != changed);
            if !changed.is_empty() {
                fields.push(cf(changed, value));
            }
            VaultEntry {
                username: username.into(),
                custom_fields: fields,
                ..VaultEntry::default()
            }
        };
        let named = |refusal: &LaunchError| match refusal {
            LaunchError::UnsupportedCharacter { field } => Some((*field, "a sign")),
            LaunchError::TooLong { field } => Some((*field, "too long")),
            other => panic!("{other:?}"),
        };
        let launched = |entry: &VaultEntry| {
            let refused = SAP_GUI_MAC.launch(LaunchContext {
                entry,
                password: Password::Handed("pw"),
            });
            match refused.map(|_| ()) {
                Err(error @ LaunchError::UnsupportedCharacter { .. }) => named(&error),
                Err(error @ LaunchError::TooLong { .. }) => named(&error),
                // No test gets any further, see `open`.
                Err(LaunchError::Io(_)) => None,
                other => panic!("{other:?}"),
            }
        };
        // Whatever reads the start of a value finds nothing in this one.
        let far = format!("{}x", " ".repeat(10_000));
        for (entry, field) in [
            (whole("N.WEISS", "", ""), None),
            (whole("N.WEISS", KEY_EXPERT, "a=b"), None),
            (whole("N&W", "", ""), Some((KEY_USER, "a sign"))),
            (whole("N&W", KEY_USER, "N.WEISS"), None),
            (
                whole("N.WEISS", KEY_USER, "N\nW"),
                Some((KEY_USER, "a sign")),
            ),
            (
                whole("N.WEISS", KEY_HOST, "host=nhp"),
                Some((KEY_HOST, "a sign")),
            ),
            (
                whole("N.WEISS", KEY_INSTANCE, "0&0"),
                Some((KEY_INSTANCE, "a sign")),
            ),
            (
                whole("N.WEISS", KEY_LANG, "D\rE"),
                Some((KEY_LANG, "a sign")),
            ),
            (
                whole("N.WEISS", KEY_CLIENT, "1=0"),
                Some((KEY_CLIENT, "a sign")),
            ),
            (
                whole("N.WEISS", KEY_HOST, &far),
                Some((KEY_HOST, "too long")),
            ),
            (
                whole("N.WEISS", KEY_INSTANCE, &far),
                Some((KEY_INSTANCE, "too long")),
            ),
            (
                whole("N.WEISS", KEY_CLIENT, &far),
                Some((KEY_CLIENT, "too long")),
            ),
            (
                whole("N.WEISS", KEY_USER, &far),
                Some((KEY_USER, "too long")),
            ),
            (
                whole("N.WEISS", KEY_LANG, &far),
                Some((KEY_LANG, "too long")),
            ),
            (
                whole("N.WEISS", KEY_EXPERT, &far),
                Some((KEY_EXPERT, "too long")),
            ),
            (whole("N.WEISS", KEY_SID, &far), Some((KEY_SID, "too long"))),
            (
                whole("N.WEISS", KEY_ROLE, &far),
                Some((KEY_ROLE, "too long")),
            ),
            // Of the two users only the one who signs in counts.
            (whole(&far, "", ""), Some((KEY_USER, "too long"))),
            (whole(&far, KEY_USER, "N.WEISS"), None),
            (whole("N.WEISS", "SAP_LINE", &far), None),
        ] {
            assert_eq!(refusal(&entry).as_ref().and_then(named), field);
            assert_eq!(launched(&entry), field);
        }
    }

    /// A password containing `&` used to be truncated at it, and the user
    /// logged in with a shorter password than the one in their vault.
    #[test]
    fn a_password_that_cannot_be_carried_is_refused_not_truncated() {
        let error = render_sapc_body("h", "00", "u", "", "", Some("before&after"), false)
            .expect_err("a truncating password must not be written");
        assert!(matches!(
            error,
            LaunchError::UnsupportedCharacter { field: "password" }
        ));
    }

    /// An empty one is none: it never becomes an empty `pass=`.
    #[test]
    fn an_empty_password_is_none() {
        for password in [None, Some("")] {
            let by_hand = Password::or_by_hand(LaunchTarget::Sap, password);
            assert!(matches!(by_hand, Password::Missing));
            assert!(matches!(password.into(), Password::Missing));
        }
    }

    /// Without the password the file has all the rest, and no word about it:
    /// an empty one would be tried.
    #[test]
    fn a_password_that_is_asked_for_there_is_not_in_the_file() {
        let entry = VaultEntry {
            username: "N.WEISS".into(),
            custom_fields: vec![
                cf(KEY_HOST, "nhq.example"),
                cf(KEY_INSTANCE, "00"),
                cf(KEY_CLIENT, "100"),
            ],
            ..VaultEntry::default()
        };
        let logon = Logon::read(&entry).expect("a system");
        let typed = "before&after";
        assert!(matches!(
            Password::or_by_hand(LaunchTarget::Sap, Some(typed)),
            Password::AskedThere
        ));
        let file = logon.launch_file(Password::AskedThere).expect("a file");
        assert_eq!(
            file,
            "conn=/H/nhq.example/S/3200&user=N.WEISS&clnt=100&expert=true"
        );

        // Any other password goes along as ever, and none is none.
        let handed = Password::or_by_hand(LaunchTarget::Sap, Some("p"));
        assert!(
            logon
                .launch_file(handed)
                .expect("a file")
                .contains("&pass=p")
        );
        let none = logon.launch_file(Password::or_by_hand(LaunchTarget::Sap, None));
        assert!(matches!(none, Err(LaunchError::NoPassword)));
        // The command line asks nobody, so it still refuses.
        let refused = logon.launch_file(Some(typed).into());
        assert!(matches!(
            refused,
            Err(LaunchError::UnsupportedCharacter { field: "password" })
        ));
    }

    /// Username, this is power-user territory only.
    #[test]
    fn user_override_via_sap_user_custom_field() {
        let body = signs_in_with(cf(KEY_USER, " service-acct "));
        assert!(body.contains("&user=service-acct&"));
    }

    /// And without `SAP_USER`, the standard Username feeds through.
    #[test]
    fn user_falls_back_to_standard_username() {
        for nothing in ["", "  "] {
            let body = signs_in_with(cf(KEY_USER, nothing));
            assert!(body.contains("&user=primary-name&"));
        }
    }

    /// 2-digit system numbers prefix to `32xx`. This is the whole
    /// reason the user pointed out the redundancy: typing "3200"
    /// every time when only the last two digits ever vary.
    #[test]
    fn resolve_instance_port_prefixes_two_digit_input() {
        assert_eq!(resolve_instance_port("00"), "3200");
        assert_eq!(resolve_instance_port("01"), "3201");
        assert_eq!(resolve_instance_port("42"), "3242");
        assert_eq!(resolve_instance_port("99"), "3299");
    }

    /// Already-resolved 4-digit ports pass through unchanged so users
    /// who stored the full value before the heuristic existed don't
    /// have their setups silently re-mangled.
    #[test]
    fn resolve_instance_port_preserves_four_digit_input() {
        assert_eq!(resolve_instance_port("3200"), "3200");
        assert_eq!(resolve_instance_port("3601"), "3601"); // message server
        assert_eq!(resolve_instance_port("3300"), "3300"); // gateway
    }

    /// Non-numeric or otherwise non-conforming values pass through
    /// untouched. We'd rather the launch fail with a clear SAP-side
    /// error than guess the user's intent.
    #[test]
    fn resolve_instance_port_passes_unrecognised_through() {
        assert_eq!(resolve_instance_port(""), "");
        assert_eq!(resolve_instance_port("abc"), "abc");
        assert_eq!(resolve_instance_port("3"), "3");
        assert_eq!(resolve_instance_port("12345"), "12345");
        assert_eq!(resolve_instance_port("0a"), "0a");
    }
}
