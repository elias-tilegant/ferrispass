//! What `ferrispass-cli` does when nobody reads what it says, or when there is
//! no room for it.
//!
//! Each test starts the CLI as a process, against a vault it has made up, with
//! the master password on descriptor 9 and an empty home folder. The shell
//! makes the pipes, so no program of another test holds an end of them open.

use std::path::{Path, PathBuf};
use std::process::Command;

use keepass::{Database, DatabaseKey, db::fields};

const MASTER_PASSWORD: &str = "cli-output-master-password";

/// So many that a pipe has no room for all of them: the CLI still writes when
/// `head` has read its line and gone.
const ENTRIES: usize = 600;

struct Fixture {
    dir: tempfile::TempDir,
    id: String,
}

struct Outcome {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("master"), format!("{MASTER_PASSWORD}\n"))
            .expect("write the password");
        for folder in ["home", "tmp"] {
            std::fs::create_dir(dir.path().join(folder)).expect("create a folder");
        }
        let mut db = Database::new();
        let mut id = String::new();
        for number in 0..ENTRIES {
            let mut root = db.root_mut();
            let mut entry = root.add_entry();
            entry.set_unprotected(fields::TITLE, format!("System {number:04}"));
            entry.set_unprotected(fields::USERNAME, "agent");
            entry.set_protected(fields::PASSWORD, "made up");
            entry.set_unprotected("SAP_HOST", "127.0.0.1");
            entry.set_unprotected("SAP_INSTANCE", "00");
            id = entry.id().to_string();
        }
        let mut file = std::fs::File::create(dir.path().join("vault.kdbx")).expect("create vault");
        db.save(&mut file, DatabaseKey::new().with_password(MASTER_PASSWORD))
            .expect("write vault");
        Self { dir, id }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Runs `line` in the shell, where `cli` starts the CLI with this vault and
    /// leaves its exit code and what it says on stderr in files.
    fn shell(&self, line: &str) -> Outcome {
        let script = format!(
            "cli() {{ $BEFORE \"$CLI\" --vault vault.kdbx --master-password-fd 9 \"$@\" \
             9<master 2>stderr; echo $? >code; }}\n{line}"
        );
        let output = Command::new("/bin/sh")
            .args(["-c", &script])
            .current_dir(self.dir.path())
            .env("CLI", env!("CARGO_BIN_EXE_ferrispass-cli"))
            .env("HOME", self.path("home"))
            .env("TMPDIR", self.path("tmp"))
            .env_remove("BEFORE")
            .stdin(std::process::Stdio::null())
            .output()
            .expect("run the shell");
        let read = |name: &str| std::fs::read_to_string(self.path(name)).expect("read a file");
        Outcome {
            code: read("code").trim().parse().expect("an exit code"),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: read("stderr"),
        }
    }
}

/// `entry list | head -1`: the CLI stops quietly, as other tools do.
#[test]
fn a_reader_that_has_enough_is_no_error() {
    let fixture = Fixture::new();
    for format in ["human", "json"] {
        let all = fixture.shell(&format!("cli --format {format} entry list | cat"));
        assert_eq!((all.code, all.stderr.as_str()), (0, ""), "{format}");
        assert!(all.stdout.len() > 100_000, "{} bytes", all.stdout.len());

        for reader in ["head -1", "head -c 1", "true"] {
            let some = fixture.shell(&format!("cli --format {format} entry list | {reader}"));
            assert_eq!(
                (some.code, some.stderr.as_str()),
                (0, ""),
                "{format} | {reader}"
            );
            assert!(all.stdout.starts_with(&some.stdout), "{format} | {reader}");
        }
    }
}

/// An error is still one when nobody reads it: the exit code says which.
#[test]
fn an_error_keeps_its_exit_code_when_nobody_reads_it() {
    let fixture = Fixture::new();
    let not_there = "entry get --id 00000000-0000-4000-8000-000000000000";
    let said = fixture.shell(&format!("cli {not_there}"));
    assert_eq!(said.code, 4, "{}", said.stderr);
    let line = format!(
        "gone() {{ \"$CLI\" --vault vault.kdbx --master-password-fd 9 {not_there} 9<master 2>&1; \
         echo $? >code; }}\n: >stderr; gone | true"
    );
    assert_eq!(fixture.shell(&line).code, 4);
}

/// A disk that is full is an error, with a code that no other failure has: the
/// command itself was carried out, so nobody should start it again for that.
/// A limit on the size of files stands in for the disk.
#[test]
fn no_room_for_the_result_is_an_error_of_its_own() {
    let fixture = Fixture::new();
    // The shell writes the files `code` and `stderr` before the limit holds.
    let limited = "( trap '' XFSZ; ulimit -f 0; exec \"$CLI\" --vault vault.kdbx \
                   --master-password-fd 9 --format json entry list 9<master 2>&3 >full ) 3>&1; \
                   echo $? >code; : >stderr";
    let outcome = fixture.shell(limited);
    assert_eq!(outcome.code, 8, "{}", outcome.stdout);
    let envelope: serde_json::Value =
        serde_json::from_str(&outcome.stdout).expect("one JSON error and nothing else");
    assert_eq!(envelope["error"]["code"], "output_failed");
}

/// The files `launch` has written its password to.
#[cfg(target_os = "macos")]
fn staged(tmp: &Path) -> Vec<PathBuf> {
    let files_in = |dir: PathBuf| std::fs::read_dir(dir).into_iter().flatten().flatten();
    files_in(tmp.to_path_buf())
        .filter(|dir| dir.path().is_dir())
        .flat_map(|dir| files_in(dir.path()))
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "sapc"))
        .collect()
}

/// `launch` says that it is done after ten seconds, when SAP GUI has read the
/// file with the password. With nobody there to read that, the file is gone
/// all the same.
///
/// The CLI runs in a sandbox that refuses every Mach lookup, so the `open` it
/// starts cannot reach Launch Services, and no SAP GUI opens.
#[cfg(target_os = "macos")]
#[test]
fn a_launch_cleans_up_when_nobody_reads_its_result() {
    let fixture = Fixture::new();
    let line = format!(
        "sandboxed() {{ /usr/bin/sandbox-exec -p '(version 1)(allow default)(deny mach-lookup)' \
         \"$@\"; }}\nBEFORE=sandboxed\ncli launch sap --id {} | true",
        fixture.id
    );
    let (send, was_there) = std::sync::mpsc::channel();
    let tmp = fixture.path("tmp");
    let looks = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < 30 {
            if !staged(&tmp).is_empty() {
                let _ = send.send(());
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    });
    let outcome = fixture.shell(&line);
    looks.join().expect("the look at the folder");
    was_there.try_recv().expect("a file was staged");
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    // `open` itself says here that it reaches nobody.
    assert!(
        !outcome.stderr.contains("panicked") && !outcome.stderr.contains("Broken pipe"),
        "{}",
        outcome.stderr
    );
    assert_eq!(staged(&fixture.path("tmp")), Vec::<PathBuf>::new());
}
