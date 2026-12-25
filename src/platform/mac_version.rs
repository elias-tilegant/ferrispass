//! Which macOS this is: "27.2". Needs no `unsafe`.

#![forbid(unsafe_code)]

/// `None` where nobody can say. Unit tests get one that is always the same.
#[cfg(all(target_os = "macos", not(test)))]
pub fn shown() -> Option<String> {
    let version = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    let whole = [version.majorVersion, version.minorVersion];
    Some(name(whole, version.patchVersion))
}

#[cfg(all(not(target_os = "macos"), not(test)))]
pub fn shown() -> Option<String> {
    None
}

#[cfg(test)]
pub fn shown() -> Option<String> {
    Some(name([27, 2], 0))
}

/// As the menu with the apple says it: without a last number that is zero.
#[cfg(any(target_os = "macos", test))]
fn name([major, minor]: [isize; 2], patch: isize) -> String {
    match patch {
        0 => format!("{major}.{minor}"),
        patch => format!("{major}.{minor}.{patch}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_as_in_the_menu_of_the_mac() {
        assert_eq!(name([27, 2], 0), "27.2");
        assert_eq!(name([26, 0], 1), "26.0.1");
    }
}
