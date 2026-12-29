//! What macOS calls this Mac and the person who uses it. The names go onto
//! the emergency sheet, and into the check of a master password somebody
//! makes up: they are the first thing to try. They are not kept anywhere.

#![forbid(unsafe_code)]

/// As in System Settings under "Sharing", such as "Anna's MacBook Air".
///
/// NSHost is deprecated for the network. This is the name from the settings,
/// and asking for it looks nothing up.
#[cfg(all(target_os = "macos", not(test)))]
#[allow(deprecated)]
pub fn name_of_this_mac() -> String {
    objc2_foundation::NSHost::currentHost()
        .localizedName()
        .map(|name| name.to_string())
        .unwrap_or_else(|| "Mac".to_owned())
}

/// The login name and the full name.
#[cfg(all(target_os = "macos", not(test)))]
pub fn names() -> Vec<String> {
    [
        objc2_foundation::NSUserName(),
        objc2_foundation::NSFullUserName(),
    ]
    .iter()
    .map(|name| name.to_string())
    .filter(|name| !name.is_empty())
    .collect()
}

#[cfg(not(target_os = "macos"))]
pub fn name_of_this_mac() -> String {
    "Mac".to_owned()
}

#[cfg(all(not(target_os = "macos"), not(test)))]
pub fn names() -> Vec<String> {
    std::env::var("USER").into_iter().collect()
}

/// Unit tests know nobody.
#[cfg(test)]
pub fn names() -> Vec<String> {
    vec!["anna".to_owned(), "Anna Zwiebelkuchen".to_owned()]
}
