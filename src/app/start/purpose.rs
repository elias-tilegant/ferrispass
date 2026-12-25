//! What the window of the start is for.
//!
//! The pages are the same whether somebody opens FerrisPass for the first
//! time or wants one more vault. What differs is which page comes first, what
//! is before it and what comes after the last one. That goes in as a value
//! where the window is opened, and no page guesses it from the vaults that
//! are there. A page that has to know for which vault it is, such as a
//! sign-in for one that is joined already, gets that vault in here as well.

use super::flow::Step;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purpose {
    /// FerrisPass knows no vault. The pages begin with the welcome and end
    /// with the shortcut and the login item.
    #[default]
    First,
    /// One more vault, in front of the main window. It is there before the
    /// first page and after the last one.
    Another(Way),
}

/// The ways to one more vault that have pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    New,
    Join,
    /// A file in iCloud Drive that was opened. A copy of it comes to this Mac
    /// first.
    File,
}

impl Purpose {
    pub fn first_page(self) -> Step {
        match self {
            Self::First => Step::Welcome,
            Self::Another(Way::New) => Step::Place,
            Self::Another(Way::Join) => Step::Join,
            Self::Another(Way::File) => Step::Open,
        }
    }

    pub fn is_another(self) -> bool {
        matches!(self, Self::Another(_))
    }

    /// Where the way back leads from a page that has none before it.
    pub(super) fn before_the_first_page(self) -> Step {
        match self {
            Self::First => Step::Welcome,
            Self::Another(_) => Step::Over,
        }
    }

    /// What comes once the vault is there.
    pub(super) fn after_the_vault(self) -> Step {
        match self {
            Self::First => Step::Ready,
            Self::Another(_) => Step::Over,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::app::start::Folders;
    use crate::app::start::flow::{Create, FirstStart};
    use crate::keepass::password_rule::WordLanguage;

    fn another(way: Way) -> FirstStart {
        let folders = Folders::new("/Users/anna".into(), false);
        FirstStart::another(way, folders, WordLanguage::German, "Haus".into(), vec![])
    }

    fn up_to_the_vault() -> (FirstStart, Create) {
        let mut start = another(Way::New);
        assert!(start.place_done(|_| Ok(())).is_none());
        let words = start.words().unwrap().password().to_owned();
        start.words_done();
        start.recall_mut().unwrap().type_text(&words);
        let create = start.check().unwrap();
        (start, create)
    }

    #[test]
    fn one_more_vault_goes_from_its_name_to_the_sheet_and_is_done() {
        assert_eq!(another(Way::New).step(), Step::Place);
        let (mut start, create) = up_to_the_vault();
        assert!(start.made(&create.path, Ok(())));
        assert_eq!(start.step(), Step::Sheet);
        assert!(!start.back());
        start.sheet_done();
        assert_eq!(start.step(), Step::Over);
        assert!(!start.holds_a_secret());
        assert_eq!(start.vault().unwrap().file(), create.path);
    }

    #[test]
    fn the_way_back_from_the_first_page_leads_out() {
        for way in [Way::New, Way::Join, Way::File] {
            let mut start = another(way);
            assert!(start.back());
            assert_eq!(start.step(), Step::Over);
        }
        // The words were shown, and are gone.
        let mut start = another(Way::New);
        start.place_done(|_| Ok(()));
        assert!(start.back() && start.holds_a_secret());
        assert!(start.back() && !start.holds_a_secret());
        assert_eq!(start.step(), Step::Over);
    }

    #[test]
    fn without_a_vault_beside_it_the_pages_are_those_of_the_first_start() {
        for way in [Way::New, Way::Join, Way::File] {
            let mut start = another(way);
            let page = start.step();
            start.becomes_the_first();
            assert_eq!(start.step(), page);
            assert!(start.files_are_for_it());
            assert!(start.back());
            assert_eq!(start.step(), Step::Welcome);
        }
        let (mut start, create) = up_to_the_vault();
        start.becomes_the_first();
        assert!(start.made(&create.path, Ok(())));
        start.sheet_done();
        assert_eq!(start.step(), Step::Ready);

        // Its window is closing.
        let mut start = another(Way::New);
        start.back();
        start.becomes_the_first();
        assert!(start.purpose().is_another());
    }

    #[test]
    fn a_lock_ends_it_and_the_vault_that_is_made_stays_locked() {
        let (mut start, create) = up_to_the_vault();
        start.lock();
        assert_eq!(start.step(), Step::Over);
        assert!(!start.holds_a_secret());
        assert!(!start.made(&create.path, Ok(())), "nobody finds it open");
        assert_eq!(start.step(), Step::Over);
    }

    #[test]
    fn a_file_is_for_the_main_window() {
        let file = Path::new("/a/b.kdbx");
        for way in [Way::New, Way::Join, Way::File] {
            let mut start = another(way);
            let page = start.step();
            assert!(start.takes_a_file());
            assert!(!start.files_are_for_it());
            assert!(!start.take_file(file));
            assert_eq!(start.step(), page);
        }
    }

    #[test]
    fn a_file_from_icloud_drive_ends_with_its_password() {
        let file = Path::new("/Users/anna/iCloud/Haus.kdbx");
        let on_its_way = || {
            let mut start = another(Way::File);
            start.fetches(file);
            assert_eq!((start.step(), start.chosen()), (Step::Unlock, Some(file)));
            start
        };
        let mut start = on_its_way();
        start.goes_on_in_the_main_window();
        assert_eq!((start.step(), start.chosen()), (Step::Over, None));
        // There is no page before it here.
        let mut start = on_its_way();
        assert!(start.back());
        assert_eq!((start.step(), start.chosen()), (Step::Over, None));
        start.fetches(file);
        assert_eq!(start.step(), Step::Over, "that window is gone");

        // It did not come. The page says so, and another one can be chosen.
        let mut start = on_its_way();
        assert!(!start.not_fetched());
        assert_eq!(start.step(), Step::Open);
        assert!(start.file_trouble().is_some());
        start.not_here();
        assert_eq!(start.step(), Step::Open, "that is for the first start");
        start.fetches(file);
        assert_eq!(start.step(), Step::Unlock);
        assert!(start.file_trouble().is_none());

        for way in [Way::New, Way::Join] {
            let mut start = another(way);
            start.fetches(file);
            assert_eq!(start.step(), another(way).step());
        }
    }

    #[test]
    fn a_shared_vault_ends_with_its_password_or_in_the_main_window() {
        let copy = Path::new("/Users/anna/FerrisPass/Team.kdbx");
        let mut start = another(Way::Join);
        start.goes_on_in_the_main_window();
        assert_eq!(start.step(), Step::Over, "it was on the list already");
        let mut start = another(Way::Join);
        start.joined(copy);
        assert_eq!((start.step(), start.chosen()), (Step::Unlock, Some(copy)));
        start.goes_on_in_the_main_window();
        assert_eq!((start.step(), start.chosen()), (Step::Over, None));

        let mut first = FirstStart::new(
            Folders::new("/Users/anna".into(), false),
            WordLanguage::German,
            "Haus".into(),
            vec![],
        );
        first.join();
        first.goes_on_in_the_main_window();
        assert_eq!(first.step(), Step::Join, "there is none yet");
    }
}
