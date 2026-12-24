//! Cards with a number: a card to pay with, or one that says who is a member.
//! The fields are those of KeePassDX, so the same vault reads well there.

use crate::domain::VaultEntry;

use super::{Source, field};

pub const KEY_NUMBER: &str = "Number";
/// The security code on the back.
pub const KEY_CVV: &str = "CVV";
pub const KEY_PIN: &str = "PIN";
/// The name on the card.
pub const KEY_HOLDER: &str = "Holder";

/// The number of the standard icon KeePassDX gives a card.
pub const CARD_ICON: usize = 37;

/// Which of its secrets a card has. The secrets themselves are not kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub has_pin: bool,
    pub has_security_code: bool,
    pub source: Source,
}

impl Card {
    /// "Number" is a word any entry can have a field for. It is the number of
    /// a card only next to another field of one, or with a card's icon.
    pub(super) fn of(entry: &VaultEntry) -> Option<Self> {
        let has = |key: &str| field(entry, key).is_some();
        let has_pin = has(KEY_PIN);
        let has_security_code = has(KEY_CVV);
        let is_card = has_pin
            || has_security_code
            || has(KEY_HOLDER)
            || entry.standard_icon == Some(CARD_ICON);
        (has(KEY_NUMBER) && is_card).then_some(Self {
            has_pin,
            has_security_code,
            source: Source::Fields,
        })
    }
}
