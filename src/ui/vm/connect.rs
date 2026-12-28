//! What the window says that connects a vault with its copy: setting that up,
//! signing in again, and how another Mac gets to the vault.
//!
//! [`copy::page`], [`there::page`], [`which::page`], [`again::page`] and
//! [`elsewhere::page`] turn the steps under `app::connect` into a [`Page`]: what
//! stands on the stage, the words, and what each button does. The window draws it
//! and carries out the [`Act`].
//!
//! - A page says what has happened to the vault, also when nothing has.
//! - The check on the way stands there only once both files are the same. That
//!   another Mac has fetched anything, nobody knows, so nobody says so.
//! - One main action at most has Return. Where the choice is somebody's own,
//!   none has.
//! - An address and a file name can have been written by somebody else. They go
//!   through [`display_untrusted`].

pub mod again;
pub mod copy;
pub mod elsewhere;
mod late;
pub mod there;
pub mod which;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Local};
use gpui::SharedString;

use crate::app::start::join::{Code, Refusal};
use crate::app::{AppState, VaultSync};
use crate::sync::config::{CloudPlace, SyncConfig, SyncProvider};
use crate::sync::link::FileLink;
use crate::ui::ds::components::Snag;
use crate::ui::ds::components::start::Leg;
use crate::ui::vm::join::{self, LinkSays, WayOn, minutes_left, page_name};
use crate::ui::vm::panel::{display_untrusted, web_url};
use crate::{tp, tr};

pub const ICLOUD: &str = CloudPlace::ICloudDrive.name();
pub const ONEDRIVE: &str = CloudPlace::OneDrive.name();

/// One page of the window.
#[derive(Clone, PartialEq)]
pub struct Page {
    pub stage: Stage,
    pub title: SharedString,
    pub lead: Option<SharedString>,
    /// The name in the lead that stands out.
    pub strong: Option<SharedString>,
    pub blocks: Vec<Block>,
    pub main: Option<Main>,
    pub others: Vec<(Act, SharedString)>,
    pub way_out: Option<WayOut>,
    /// Something went wrong. Nothing moves beside that.
    pub is_wrong: bool,
}

/// What stands above the sheet.
#[derive(Clone, PartialEq)]
pub enum Stage {
    /// The bar and nothing else.
    Low,
    Route(Route),
    /// The code for the browser. Without letters it is still on its way, or
    /// good for nothing any more.
    Code(SharedString),
    Asleep,
    /// Ferris over what is missing or did not work.
    Beside(Snag),
}

/// The way of the file, from this Mac over the place in between to the others.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    /// None as long as nobody has chosen one.
    pub place: Option<SharedString>,
    /// There is a file.
    pub is_there: bool,
    pub first: Leg,
    /// None where the other Macs have no part in it.
    pub second: Option<Leg>,
}

impl Route {
    fn to(place: &'static str, is_there: bool, first: Leg, second: Leg) -> Stage {
        Stage::Route(Self {
            place: Some(place.into()),
            is_there,
            first,
            second: Some(second),
        })
    }

    /// Between this Mac and the place alone, if anybody knows it.
    fn back_to(place: Option<SharedString>, first: Leg) -> Stage {
        Stage::Route(Self {
            place,
            is_there: true,
            first,
            second: None,
        })
    }

    /// What VoiceOver reads for the picture.
    pub fn says(&self) -> SharedString {
        let place = self.place.clone();
        let place = place.unwrap_or_else(|| tr!("connect.route.somewhere"));
        let names = format!("{}, {place}", tr!("connect.route.this_mac"));
        let state = match self.first {
            Leg::Plain => return names.into(),
            Leg::Open => tr!("connect.route.open"),
            Leg::Runs => tr!("connect.route.runs"),
            Leg::Connected => tr!("connect.route.connected"),
            Leg::Interrupted => tr!("connect.route.interrupted"),
        };
        format!("{names}: {state}").into()
    }
}

/// What lies between the lead and the main action, from the top.
#[derive(Clone, PartialEq)]
pub enum Block {
    /// A line over what belongs to it.
    Heading(SharedString),
    /// What somebody chooses from, with a digit each.
    Ways(Vec<Way>),
    Facts(Vec<Fact>),
    /// What somebody does, one after the other.
    Steps(Vec<Step>),
    /// What FerrisPass does, and how many of these are done.
    Doing(Vec<SharedString>, usize),
    /// FerrisPass waits for somebody, and how long it still can.
    Waiting(SharedString, SharedString),
    /// A text for somebody else.
    Letter(join::Letter),
    /// A field for the password of the file there, and what is wrong with the one
    /// that stands in it.
    Password(Option<SharedString>),
    /// A field for a link, and what is known of the one that stands in it.
    Link(LinkSays),
    /// What somebody can choose from, below a field to search in it.
    List(Vec<join::Row>),
    Small(SharedString),
    /// Something to look at twice.
    Attention(SharedString),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub act: Act,
    pub name: SharedString,
    pub about: SharedString,
    /// What the empty square on the stage is called meanwhile.
    pub place: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub name: SharedString,
    pub says: SharedString,
    /// It is the name of a file.
    pub is_a_file: bool,
    pub second: Option<SharedString>,
}

impl Fact {
    fn new(name: SharedString, says: SharedString) -> Self {
        Self {
            name,
            says,
            is_a_file: false,
            second: None,
        }
    }

    fn file(name: SharedString, file: &str) -> Self {
        Self {
            is_a_file: true,
            ..Self::new(name, display_untrusted(file))
        }
    }

    fn second(self, second: SharedString) -> Self {
        Self {
            second: Some(second),
            ..self
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub says: SharedString,
    /// The name of a file in it.
    pub file: Option<SharedString>,
    pub second: Option<SharedString>,
    pub does: Option<(Act, SharedString)>,
}

impl Step {
    fn new(says: SharedString) -> Self {
        Self {
            says,
            file: None,
            second: None,
            does: None,
        }
    }

    fn with_file(says: SharedString, file: SharedString) -> Self {
        Self {
            file: Some(file),
            ..Self::new(says)
        }
    }

    fn second(self, second: SharedString) -> Self {
        Self {
            second: Some(second),
            ..self
        }
    }
}

/// The button at the foot of the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Main {
    /// None while there is nothing to press yet.
    pub act: Option<Act>,
    pub label: SharedString,
    /// Return presses it. Not where it leads into another program that then has
    /// the keyboard, and not before what it needs is there.
    pub has_return: bool,
    /// What is missing before it does anything.
    pub why_not: Option<SharedString>,
}

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Act {
    ICloudDrive,
    OneDrive,
    /// Where the switch for iCloud Drive is.
    SystemSettings,
    OtherPlace,
    /// Asks for a code, and opens the browser once it is there.
    SignIn,
    NewCode,
    /// Copies the code and opens the browser.
    ToTheBrowser,
    CopyCode,
    OpenThePage,
    SaysNo,
    /// Somebody else has to allow it.
    AskTheIt,
    CopyLetter,
    OtherAccount,
    Create,
    OtherFolder,
    SecondCopy,
    TryAgain,
    /// The copy is there and lacks a sign-in.
    SignInForIt,
    // A file that is there already.
    ItIsThere,
    /// Tries the password that stands in the field.
    Check,
    SyncWithIt,
    AnotherFile,
    // Which file it is.
    TakeIt,
    WithTheLink,
    PasteLink,
    WithoutLink,
    ShowTheCopy,
    /// How another Mac gets to the vault.
    OtherMac,
    CopyLink,
    Unlock,
    /// It asks what the sync cannot decide.
    MainWindow,
    /// The page of the vault there says what helps.
    Settings,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WayOut {
    Back,
    Cancel,
}

impl Page {
    /// What the ways on the page lead to, in their order.
    pub fn ways(&self) -> Vec<Act> {
        let ways = self.blocks.iter().filter_map(|block| match block {
            Block::Ways(ways) => Some(ways),
            _ => None,
        });
        ways.flatten().map(|way| way.act).collect()
    }

    /// Whether it says what somebody does, one after the other.
    pub fn has_steps(&self) -> bool {
        (self.blocks.iter()).any(|block| matches!(block, Block::Steps(_)))
    }

    fn new(stage: Stage, title: SharedString) -> Self {
        Self {
            stage,
            title,
            lead: None,
            strong: None,
            blocks: Vec::new(),
            main: None,
            others: Vec::new(),
            way_out: None,
            is_wrong: false,
        }
    }

    fn lead(self, lead: SharedString) -> Self {
        Self {
            lead: Some(lead),
            ..self
        }
    }

    fn strong(self, name: SharedString) -> Self {
        Self {
            strong: Some(name),
            ..self
        }
    }

    fn block(mut self, block: Block) -> Self {
        self.blocks.push(block);
        self
    }

    fn main(self, act: Act, label: SharedString) -> Self {
        let main = Main {
            act: Some(act),
            label,
            has_return: act != Act::SystemSettings,
            why_not: None,
        };
        Self {
            main: Some(main),
            ..self
        }
    }

    /// The button is there from the beginning, and does nothing as long as there is a
    /// `why_not`.
    fn needs(mut self, why_not: Option<SharedString>) -> Self {
        if let Some(main) = &mut self.main {
            main.has_return &= why_not.is_none();
            main.why_not = why_not;
        }
        self
    }

    /// Somebody has pressed the button all the same. The last line says what is
    /// missing, unless the one about a link does.
    pub fn pressed_too_soon(mut self) -> Self {
        let about_a_link =
            |block: &Block| matches!(block, Block::Link(says) if *says != LinkSays::Nothing);
        if let Some(why_not) = self.main.as_ref().and_then(|main| main.why_not.clone())
            && !self.blocks.iter().any(about_a_link)
        {
            let was_small = Block::Small(why_not.clone());
            self.blocks.retain(|block| *block != was_small);
            self.blocks.push(Block::Attention(why_not));
        }
        self
    }

    /// An answer is on its way, and the button says so.
    fn waits(self) -> Self {
        let main = Main {
            act: None,
            label: tr!("join.waits"),
            has_return: false,
            why_not: None,
        };
        Self {
            main: Some(main),
            ..self
        }
    }

    fn other(mut self, act: Act, label: SharedString) -> Self {
        self.others.push((act, label));
        self
    }

    fn back(self) -> Self {
        Self {
            way_out: Some(WayOut::Back),
            ..self
        }
    }

    fn cancel(self) -> Self {
        Self {
            way_out: Some(WayOut::Cancel),
            ..self
        }
    }

    fn wrong(self) -> Self {
        Self {
            is_wrong: true,
            ..self
        }
    }

    /// Everything that can be pressed on it, but for the way out.
    pub fn acts(&self) -> Vec<Act> {
        let mut acts = Vec::new();
        for block in &self.blocks {
            match block {
                Block::Ways(ways) => acts.extend(ways.iter().map(|way| way.act)),
                Block::Steps(steps) => {
                    acts.extend(steps.iter().filter_map(|step| Some(step.does.as_ref()?.0)));
                }
                _ => {}
            }
        }
        acts.extend(self.main.as_ref().and_then(|main| main.act));
        acts.extend(self.others.iter().map(|(act, _)| *act));
        acts
    }
}

/// What the pages need to know about the vault itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub name: SharedString,
    /// The file on this Mac.
    pub file: PathBuf,
    /// It is on the list of the vaults.
    pub is_listed: bool,
    /// The file itself is in iCloud Drive.
    pub in_icloud: bool,
    pub is_open: bool,
    /// The file is there and has what was saved last. Only then a page may say where
    /// somebody's changes are.
    pub has_the_last_save: bool,
    pub has_password: bool,
    pub key_file: Option<PathBuf>,
    pub sync: Option<VaultSync>,
    /// How it syncs, also while it is locked.
    pub settings: Option<SyncConfig>,
    /// The other vaults with the same sign-in.
    pub others: Vec<SharedString>,
    /// How large the file is, in bytes.
    pub size: Option<u64>,
    pub now: DateTime<Local>,
}

/// What takes a vault to other Macs. A copy that somebody moves in iCloud Drive is
/// still the same one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tie {
    Copy(SyncProvider, String, String),
    /// The vault is in iCloud Drive itself.
    ItsOwnFile,
    Nothing,
}

impl Facts {
    /// Reads files, so not for every frame. `others` have the same sign-in.
    /// `known` are the settings from the last time: they count if nobody can read
    /// them now. They are replaced as a whole, so this waits for nobody who writes
    /// them.
    pub fn read(
        vault: &Path,
        others: &[PathBuf],
        known: Option<&SyncConfig>,
        state: &AppState,
    ) -> Self {
        let open = state.unlocked_vault(vault);
        let size = std::fs::metadata(vault).ok().map(|file| file.len());
        let settings = crate::sync::config::load_unlocked(vault);
        Self {
            name: state.name_in_the_list(vault),
            file: vault.to_path_buf(),
            is_listed: state.known_vaults().iter().any(|it| it.path == vault),
            in_icloud: size.is_some() && crate::sync::icloud::is_icloud_item(vault),
            is_open: open.is_some(),
            has_the_last_save: size.is_some() && state.last_save_is_in_the_file(vault),
            has_password: open.as_ref().is_none_or(|open| open.has_password),
            key_file: open.as_ref().and_then(|open| open.key_file.clone()),
            sync: open.and_then(|open| open.sync),
            settings: settings.unwrap_or_else(|_| known.cloned()),
            others: others
                .iter()
                .map(|vault| state.name_in_the_list(vault))
                .collect(),
            size,
            now: Local::now(),
        }
    }

    /// What somebody needs for the vault, beside the account.
    fn needs(&self) -> Needs {
        match (self.has_password, self.key_file.is_some()) {
            (true, false) => Needs::Password,
            (true, true) => Needs::Both,
            (false, _) => Needs::KeyFile,
        }
    }

    /// What a page about the way to other Macs talks about.
    pub fn tie(&self) -> Tie {
        match &self.settings {
            Some(settings) => Tie::Copy(
                settings.provider,
                settings.drive_id.clone(),
                settings.item_id.clone(),
            ),
            None if self.in_icloud => Tie::ItsOwnFile,
            None => Tie::Nothing,
        }
    }

    /// The address of the copy, if FerrisPass on another Mac can join with it.
    pub fn link(&self) -> Option<String> {
        let settings = self.settings.as_ref();
        let settings = settings.filter(|it| it.provider == SyncProvider::SharePoint)?;
        FileLink::from_pasted(&settings.remote_url)?;
        web_url(&settings.remote_url)
    }
}

/// `says` what did not happen. The vault works as always then, unless its changes do
/// not get into the file.
fn and_it_works(says: SharedString, facts: &Facts) -> SharedString {
    match facts.has_the_last_save {
        true => format!("{says} {}", tr!("connect.works")).into(),
        false => says,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Needs {
    Password,
    Both,
    KeyFile,
}

/// The page with a code, before the browser and while somebody is in it.
/// `account` is the one that has to be used.
fn code_page(code: &Code, is_in_browser: bool, account: Option<&str>, now: SystemTime) -> Page {
    let page = page_name(&code.address);
    let account = account.map(display_untrusted);
    let text = tr!("join.code.text", page = page);
    let text = match &account {
        Some(account) => {
            let which = tr!("connect.code.with_account", account = account);
            format!("{text} {which}").into()
        }
        None => text,
    };
    let left = tp!("join.code.valid", minutes_left(code, now).unwrap_or(0));
    let stage = Stage::Code(code.code.clone().into());
    let page = Page {
        strong: account,
        ..Page::new(stage, tr!("join.code.title")).lead(text)
    };
    if !is_in_browser {
        return page.main(Act::ToTheBrowser, tr!("connect.code.copy_and_open"));
    }
    page.block(Block::Waiting(tr!("join.code.waiting"), left))
        .main(Act::CopyCode, tr!("join.code.copy"))
        .other(Act::OpenThePage, tr!("join.code.open_again"))
        .other(Act::SaysNo, tr!("join.code.says_no"))
}

/// The code is on its way.
fn wait_page() -> Page {
    Page::new(Stage::Code("".into()), tr!("connect.wait.title"))
        .lead(tr!("connect.wait.text"))
        .waits()
}

fn expired_page() -> Page {
    Page::new(Stage::Code("".into()), tr!("join.code.over.title"))
        .lead(tr!("join.code.over.text"))
        .main(Act::NewCode, tr!("join.code.new"))
}

/// Microsoft let nobody in. `settings` are of the copy, if there is one, and
/// `asks` says whether somebody wants the text for the IT although nobody knows
/// of an organization.
fn blocked_page(refusal: Option<Refusal>, settings: Option<&SyncConfig>, asks: bool) -> Page {
    let link = settings.and_then(|it| FileLink::from_pasted(&it.remote_url));
    let kept_by = link.and_then(|link| link.organization());
    let is_managed = refusal == Some(Refusal::ForTheAdministrator);
    let has_a_copy = settings.is_some();
    let blocked = join::blocked(kept_by.as_deref(), None, is_managed || asks, has_a_copy);
    refused(blocked)
}

fn refused(blocked: join::BlockedPage) -> Page {
    let page = Page::new(Stage::Low, blocked.title).lead(blocked.text);
    let anew = tr!("join.blocked.sign_in_again");
    let page = match blocked.way {
        WayOn::Ask(letter) => page
            .block(Block::Letter(letter))
            .block(Block::Small(tr!("join.blocked.then")))
            .main(Act::CopyLetter, tr!("join.blocked.letter.copy"))
            .other(Act::NewCode, anew),
        WayOn::Try(rows) => {
            let facts = rows.into_iter().map(|(name, says)| Fact::new(name, says));
            page.block(Block::Facts(facts.collect()))
                .main(Act::NewCode, anew)
                .other(Act::AskTheIt, tr!("join.blocked.letter.title"))
        }
    };
    page.wrong()
}

fn try_again(page: Page) -> Page {
    page.main(Act::TryAgain, tr!("join.looking.again"))
}

/// The name a file has on the page.
fn file_name(file: &Path) -> SharedString {
    let name = file.file_name().unwrap_or_default();
    display_untrusted(&name.to_string_lossy())
}

#[cfg(test)]
mod tests;
