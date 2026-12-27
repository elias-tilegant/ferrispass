//! How the vault gets to another Mac. The steps depend on where the copy is and
//! on what opens the vault.
//!
//! FerrisPass never copies a key file and never puts one next to the vault:
//! there it would open it for anybody who gets into the account.

use std::path::PathBuf;

use gpui::SharedString;

use super::copy::folder_in_icloud;
use super::{Act, Block, Facts, ICLOUD, Leg, Needs, Page, Route, Stage, Step, file_name};
use crate::app::start::sheet;
use crate::app::{SyncQuestion, SyncStage};
use crate::sync::config::{CloudPlace, SyncConfig};
use crate::tr;
use crate::ui::vm::panel::display_untrusted;

/// Where another Mac finds the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The copy there.
    ICloudDrive(PathBuf),
    /// OneDrive or SharePoint. `is_own` if it is in somebody's own OneDrive.
    Microsoft { is_own: bool },
}

/// The page for a vault that has a copy, or that is in iCloud Drive itself. The
/// window closes once neither is so.
pub fn page(facts: &Facts) -> Page {
    let settings = facts.settings.as_ref();
    let (place, name, says) = match settings.map(SyncConfig::place) {
        Some(CloudPlace::ICloudDrive) => (
            Place::ICloudDrive(PathBuf::from(
                settings.map_or("", |settings| &settings.remote_url),
            )),
            ICLOUD.into(),
            tr!("connect.elsewhere.text"),
        ),
        Some(at) => {
            let is_own = at == CloudPlace::OneDrive;
            let place = Place::Microsoft { is_own };
            (place, at.name().into(), tr!("connect.elsewhere.text"))
        }
        None if facts.in_icloud => (
            Place::ICloudDrive(facts.file.clone()),
            ICLOUD.into(),
            tr!("connect.elsewhere.itself"),
        ),
        None => {
            return Page::new(Stage::Low, tr!("connect.elsewhere.title"))
                .lead(tr!("vault_settings.sync.none"))
                .main(Act::Done, tr!("connect.done.close"));
        }
    };
    let stage = match facts.needs() {
        // Five steps, and the stage makes room for them.
        Needs::Both | Needs::KeyFile => Stage::Low,
        Needs::Password => Stage::Route(Route {
            place: Some(name),
            is_there: true,
            first: match (settings, &facts.sync) {
                (Some(_), Some(sync)) if sync.stage == SyncStage::UpToDate => Leg::Connected,
                _ => Leg::Plain,
            },
            second: Some(Leg::Plain),
        }),
    };
    let page = Page::new(stage, tr!("connect.elsewhere.title"))
        .lead(says)
        .block(Block::Steps(steps(&place, facts)))
        .main(Act::Done, tr!("connect.done.close"));
    match place {
        Place::ICloudDrive(_) => page.other(Act::ShowTheCopy, tr!("vault_settings.file.show")),
        Place::Microsoft { .. } => page,
    }
}

pub(super) fn steps(place: &Place, facts: &Facts) -> Vec<Step> {
    let mut steps = Vec::new();
    match place {
        Place::ICloudDrive(_) => steps.push(Step::new(tr!("connect.elsewhere.apple_account"))),
        Place::Microsoft { .. } if facts.link().is_some() => steps.push(Step {
            does: Some((Act::CopyLink, tr!("connect.elsewhere.copy_link"))),
            ..Step::new(tr!("connect.elsewhere.link")).second(tr!("connect.elsewhere.send"))
        }),
        Place::Microsoft { .. } => {}
    }
    if let Some(key_file) = &facts.key_file {
        let name = file_name(key_file);
        steps.push(
            Step::with_file(tr!("connect.elsewhere.key_file", file = name), name)
                .second(tr!("connect.elsewhere.airdrop")),
        );
    }
    match place {
        Place::ICloudDrive(file) => {
            let first = tr!("start.welcome.existing.title");
            let beside = command(tr!("action.open_vault_file.label"));
            steps.push(
                open_there(first).second(tr!("connect.elsewhere.open_beside", title = beside)),
            );
            let name = file_name(file);
            let says = match file.parent().and_then(folder_in_icloud) {
                Some(folder) => tr!(
                    "connect.elsewhere.take.in_a_folder",
                    file = name,
                    folder = folder
                ),
                None => tr!("connect.elsewhere.take.at_the_top", file = name),
            };
            steps.push(Step::with_file(says, name));
        }
        Place::Microsoft { is_own } => {
            let join = tr!("join.link.title");
            let step = open_there(join);
            steps.push(match is_own {
                true => step.second(tr!("connect.elsewhere.join_own")),
                false => step,
            });
            steps.push(match facts.link() {
                Some(_) => Step::new(tr!("connect.elsewhere.paste")),
                None => Step::new(tr!(
                    "connect.elsewhere.without_link",
                    verb = tr!("join.link.none")
                ))
                .second(tr!("connect.elsewhere.choose")),
            });
        }
    }
    let verb = tr!("lock.key_file.use");
    steps.push(match facts.needs() {
        Needs::Password => password(facts, None),
        Needs::Both => password(
            facts,
            Some(tr!("connect.elsewhere.with_key_file", verb = verb)),
        ),
        Needs::KeyFile => Step::new(tr!("connect.elsewhere.key_file_alone", verb = verb)),
    });
    steps
}

/// Where FerrisPass comes from, and what to choose in it.
fn open_there(title: SharedString) -> Step {
    Step::new(tr!(
        "connect.elsewhere.open",
        address = sheet::address(),
        title = title
    ))
}

/// The master password, and which one it is.
fn password(facts: &Facts, key_file: Option<SharedString>) -> Step {
    let own = SyncStage::Question(SyncQuestion::OtherPassword);
    let sync = facts.sync.as_ref();
    let (says, old) = match sync.map(|sync| (sync.stage == own, sync.old_password)) {
        Some((true, _)) => (tr!("connect.elsewhere.its_password"), None),
        Some((_, true)) => (
            tr!("connect.elsewhere.password"),
            Some(tr!("connect.elsewhere.old_password")),
        ),
        _ => (tr!("connect.elsewhere.password"), None),
    };
    let more: Vec<_> = old.into_iter().chain(key_file).collect();
    match more.is_empty() {
        true => Step::new(says),
        false => Step::new(says).second(more.join(" ").into()),
    }
}

/// The name of a command in a sentence, without the sign that it asks for more.
fn command(label: SharedString) -> SharedString {
    let name = label.trim_end_matches('…').trim_end();
    display_untrusted(name)
}
