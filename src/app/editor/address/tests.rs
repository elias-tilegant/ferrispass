use super::*;

fn parts(url: &str) -> (Option<ServerProgram>, String, String) {
    let parts = ServerAddress::of(url);
    (parts.program, parts.address.to_string(), parts.port)
}

#[test]
fn an_address_comes_apart_and_goes_together_again() {
    use ServerProgram::{Rdp, Ssh, Vnc};
    for (url, program, address, port) in [
        ("ssh://db02.example:22", Some(Ssh), "db02.example", "22"),
        ("ssh://db02.example", Some(Ssh), "db02.example", ""),
        ("rdp://10.0.0.7:3390", Some(Rdp), "10.0.0.7", "3390"),
        ("vnc://db02", Some(Vnc), "db02", ""),
        ("db02:2222", None, "db02", "2222"),
        ("db02", None, "db02", ""),
        ("", None, "", ""),
        ("ssh://root@db02:22/srv", Some(Ssh), "root@db02/srv", "22"),
        ("ssh://root:pw@db02:22", Some(Ssh), "root:pw@db02", "22"),
        ("ssh://root:123@db02", Some(Ssh), "root:123@db02", ""),
        ("ssh://[2001:db8::7]:22", Some(Ssh), "[2001:db8::7]", "22"),
        ("ssh://2001:db8::7", Some(Ssh), "2001:db8::7", ""),
        ("ssh://db02:abc", Some(Ssh), "db02:abc", ""),
        // No port has a number like that. It stays as it is.
        ("ssh://db02:99999", Some(Ssh), "db02:99999", ""),
        // Only the front of an address says what it is for.
        (
            "ssh://db02/?next=https://other",
            Some(Ssh),
            "db02/?next=https://other",
            "",
        ),
        ("db02/?next=ssh://other", None, "db02/?next=ssh://other", ""),
        (
            "https://db02.example:8443",
            None,
            "https://db02.example:8443",
            "",
        ),
    ] {
        assert_eq!(parts(url), (program, address.into(), port.into()), "{url}");
        if url != "ssh://2001:db8::7" {
            assert_eq!(ServerAddress::of(url).url(None), url);
        }
    }
    assert_eq!(parts(" SSH://db02 ").0, Some(Ssh));
    // Without the brackets its end would read as the port.
    let mut ipv6 = ServerAddress::of("ssh://2001:db8::7");
    ipv6.port = "22".into();
    assert_eq!(ipv6.url(None), "ssh://[2001:db8::7]:22");
}

#[test]
fn what_nobody_chose_is_the_usual_and_what_was_typed_goes_first() {
    let address = |program, address: &str, port: &str| ServerAddress {
        program,
        address: Zeroizing::new(address.into()),
        port: port.into(),
    };
    let usual = Some(ServerProgram::Ssh);
    let rdp = Some(ServerProgram::Rdp);
    for (parts, url) in [
        (address(None, "db02", ""), "ssh://db02"),
        (address(rdp, "db02", "3390"), "rdp://db02:3390"),
        (address(rdp, " db02 ", " "), "rdp://db02"),
        (address(rdp, "", "3390"), ""),
        (address(rdp, "ssh://db02:2222", "3390"), "ssh://db02:2222"),
        (address(None, "https://db02", "22"), "https://db02"),
    ] {
        assert_eq!(parts.url(usual), url);
    }
}

#[test]
fn a_chosen_program_replaces_the_browser() {
    let mut address = ServerAddress::of("https://db02.example/x");
    address.choose(ServerProgram::Rdp);
    assert_eq!(address.url(None), "rdp://db02.example/x");
}

/// The port of the server is not in sight while there is a website.
#[test]
fn a_port_does_not_come_back_with_another_address() {
    for (website, url) in [
        ("https://other.example", "ssh://other.example"),
        ("https://other.example:8443", "ssh://other.example:8443"),
    ] {
        let mut address = ServerAddress::of("rdp://db02.example:3390");
        address.address = Zeroizing::new(website.into());
        assert_eq!(address.parts().port, "");
        address.choose(ServerProgram::Ssh);
        assert_eq!(address.url(None), url);
    }
}

#[test]
fn debug_does_not_show_the_address() {
    let text = format!("{:?}", ServerAddress::of("ssh://root:geheim@db02"));
    assert!(!text.contains("geheim") && !text.contains("db02"), "{text}");
}
