//! Wi-Fi networks, with the field KeePassDX has for the name of one.

use crate::domain::VaultEntry;

use super::{Source, field};

/// The name of the network. The password is the one of the entry. KeePassDX
/// also has a field `Type`, "WPA2" for one, which stays as it is.
pub const KEY_SSID: &str = "SSID";

/// How a network is encrypted, in a vault from KeePassDX. Any entry can have a
/// field of that name, so it says nothing by itself.
pub const KEY_NETWORK_TYPE: &str = "Type";

/// The number of the standard icon KeePassDX gives a network.
pub const WIFI_ICON: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wifi {
    pub source: Source,
}

impl Wifi {
    pub(super) fn of(entry: &VaultEntry) -> Option<Self> {
        field(entry, KEY_SSID)?;
        Some(Self {
            source: Source::Fields,
        })
    }
}
