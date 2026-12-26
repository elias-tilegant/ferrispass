use super::*;

/// The path of the vault can lead into a folder that somebody else shares, and so
/// can the one that the file has moved to.
#[test]
fn a_file_that_cannot_be_read_here_does_not_say_where_it_is() {
    let path = PathBuf::from("/Volumes/Team Nordhafen/Haus.kdbx");
    let io = || std::io::Error::from_raw_os_error(13);
    let errors = [
        SaveError::TargetChanged {
            expected: "/Volumes/Team Nordhafen".into(),
            actual: path.clone(),
        },
        SaveError::InvalidTarget(path.clone()),
        SaveError::ExternalModification(path.clone()),
        SaveError::UnboundTargetExists(path.clone()),
        SaveError::HardlinkedTarget(path.clone()),
        SaveError::OpenLock {
            path: path.clone(),
            source: io(),
        },
        SaveError::Lock { path, source: io() },
        SaveError::ReadRevision(io()),
    ];
    let names_it = |error: &SaveError| {
        let failed = NotSynced::from(&unread_here(error));
        assert_eq!(failed.why, SyncFailure::Other);
        let said = failed.exactly().expect("the error itself");
        assert!(said.starts_with("Local vault changed before sync: "));
        said.contains("Haus") || said.contains('/')
    };
    let naming = errors.iter().enumerate().filter(|(_, it)| names_it(it));
    let naming: Vec<_> = naming.map(|(number, _)| number).collect();
    assert!(naming.is_empty(), "the errors {naming:?} name the file");
}
