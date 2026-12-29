//! `scripts/check.sh` checks a change with the steps of GitHub. The slow ones
//! only call cargo. Tried here are the list of the steps and the two searches
//! for dashes, because a search that is broken looks like a clean result.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const EM_DASH: &str = "\u{2014}";
const EN_DASH: &str = "\u{2013}";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// A repository with nothing in it but the script.
struct Repository(tempfile::TempDir);

impl Repository {
    fn new() -> Self {
        let made = Self(tempfile::tempdir().expect("a folder"));
        std::fs::create_dir(made.path().join("scripts")).expect("a folder");
        std::fs::copy(
            root().join("scripts/check.sh"),
            made.path().join("scripts/check.sh"),
        )
        .expect("the script");
        made.git(&["init", "--quiet", "--initial-branch=master"]);
        made.commit("the script");
        made
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    /// Without the settings of the person who runs the tests, and without what
    /// git tells its hooks: `GIT_DIR` would lead from here into the repository
    /// the hook belongs to.
    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command
            .current_dir(self.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("XDG_CONFIG_HOME", self.path())
            .env_remove("GITHUB_ACTIONS")
            .env_remove("BASE_SHA")
            .env_remove("HEAD_SHA");
        command
    }

    fn git(&self, arguments: &[&str]) -> String {
        let out = self
            .command("git")
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(arguments)
            .output()
            .expect("run git");
        assert!(out.status.success(), "{}", text(&out));
        String::from_utf8(out.stdout)
            .expect("text")
            .trim()
            .to_owned()
    }

    fn commit(&self, message: &str) -> String {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn write(&self, name: &str, contents: impl AsRef<[u8]>) {
        std::fs::write(self.path().join(name), contents).expect("a file");
    }

    fn check(&self, step: &str, environment: &[(&str, &str)]) -> Output {
        self.command("bash")
            .args(["scripts/check.sh", step])
            .envs(environment.iter().copied())
            .output()
            .expect("run check.sh")
    }
}

/// Otherwise something could pass here and fail there.
#[test]
fn github_runs_the_same_steps() {
    let out = Command::new("bash")
        .arg(root().join("scripts/check.sh"))
        .arg("--list")
        .output()
        .expect("run check.sh");
    assert!(out.status.success(), "{}", text(&out));
    let mut here: Vec<String> = String::from_utf8(out.stdout)
        .expect("text")
        .lines()
        .map(str::to_owned)
        .collect();
    // An action does this one, in a job of its own.
    let audit = here.iter().position(|step| step == "audit");
    here.remove(audit.expect("audit is a step"));
    here.sort();

    let workflow =
        std::fs::read_to_string(root().join(".github/workflows/ci.yml")).expect("ci.yml");
    let mut there: Vec<String> = workflow
        .lines()
        .filter_map(|line| {
            line.trim_start()
                .trim_start_matches("- ")
                .strip_prefix("run:")
        })
        .map(|command| {
            let step = command.trim().strip_prefix("scripts/check.sh ");
            step.unwrap_or_else(|| panic!("only GitHub runs{command}"))
                .to_owned()
        })
        .collect();
    there.sort();
    assert_eq!(here, there);
    let audit = "- uses: rustsec/audit-check@";
    assert!(
        workflow
            .lines()
            .any(|line| line.trim_start().starts_with(audit))
    );
}

#[test]
fn a_dash_in_a_file_is_found() {
    let repository = Repository::new();
    repository.write("clean.md", "one - two\n");
    let out = repository.check("dashes", &[]);
    assert!(out.status.success(), "{}", text(&out));

    // First new, then known to git. The names need care too.
    for (dash, name) in [(EM_DASH, "a new page.md"), (EN_DASH, "-q")] {
        repository.write(name, format!("first\none {dash} two\n"));
        for _ in 0..2 {
            let out = repository.check("dashes", &[]);
            assert_eq!(out.status.code(), Some(1));
            assert!(text(&out).contains(&format!("{name}:2:")), "{}", text(&out));
            repository.commit("a page");
        }
        std::fs::remove_file(repository.path().join(name)).expect("a file");
        let out = repository.check("dashes", &[]);
        assert!(out.status.success(), "{}", text(&out));
    }

    // Neither what git leaves out nor a picture counts.
    repository.write(".gitignore", "built.md\n");
    repository.write("built.md", format!("one {EM_DASH} two\n"));
    repository.write("picture.png", format!("{EM_DASH}\0\n"));
    let out = repository.check("dashes", &[]);
    assert!(out.status.success(), "{}", text(&out));
}

#[test]
fn a_search_git_cannot_do_is_a_failure() {
    let repository = Repository::new();
    let out = repository.check("dashes", &[("GIT_DIR", "/nowhere")]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out).contains("cannot search"), "{}", text(&out));

    // Both ends are there, and a commit between them is damaged.
    let base = repository.commit("first");
    let middle = repository.commit("second");
    let head = repository.commit("third");
    let (folder, file) = middle.split_at(2);
    let object = repository.path().join(".git/objects").join(folder);
    std::fs::remove_file(object.join(file)).expect("the commit");
    let out = repository.check("commits", &[("BASE_SHA", &base), ("HEAD_SHA", &head)]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out).contains("cannot list"), "{}", text(&out));
    repository.git(&["update-ref", "refs/remotes/origin/master", &base]);
    let out = repository.check("commits", &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out).contains("no way from master"), "{}", text(&out));
}

#[test]
fn a_dash_in_a_commit_message_is_found() {
    let repository = Repository::new();
    let old = repository.commit(&format!("before {EM_DASH} the rule"));
    let clean = repository.commit("one - two");
    // The first push of a branch: GitHub names no commit, only zeros.
    let zeros = "0".repeat(40);
    for (dash, master) in [(EM_DASH, "origin"), (EN_DASH, "upstream")] {
        repository.git(&["reset", "--quiet", "--hard", &clean]);
        let new = repository.commit(&format!("a subject\n\none {dash} two"));
        repository.commit("and one more");
        let master = format!("refs/remotes/{master}/master");
        repository.git(&["update-ref", &master, &old]);
        for environment in [
            &[][..],
            &[("BASE_SHA", &*clean), ("HEAD_SHA", &*new)],
            &[("BASE_SHA", &*zeros), ("HEAD_SHA", &*new)],
        ] {
            let out = repository.check("commits", environment);
            assert_eq!(out.status.code(), Some(1), "{}", text(&out));
            let found = text(&out);
            assert!(found.contains(&new[..7]) && found.contains("a subject"));
            assert!(!found.contains("the rule") && !found.contains("one more"));
        }
        // Neither what was there before nor what came later counts.
        for (base, head) in [(&old, &*clean), (&zeros, &*clean), (&new, "HEAD")] {
            let out = repository.check("commits", &[("BASE_SHA", base), ("HEAD_SHA", head)]);
            assert!(out.status.success(), "{}", text(&out));
        }
        repository.git(&["update-ref", "-d", &master]);
    }
}

#[test]
fn commits_need_something_to_compare_with() {
    let repository = Repository::new();
    repository.commit(&format!("one {EM_DASH} two"));
    let out = repository.check("commits", &[]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("no master to compare"));
    // On GitHub everything is fetched, so there it is a mistake.
    let out = repository.check("commits", &[("GITHUB_ACTIONS", "true")]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out).contains("::error::there is no master"));
    // Beside another step it is not called "ok" either.
    let out = repository
        .command("bash")
        .args(["scripts/check.sh", "dashes", "commits"])
        .output()
        .expect("run check.sh");
    assert!(out.status.success(), "{}", text(&out));
    let result = |step: &str| {
        text(&out)
            .lines()
            .filter_map(|line| line.strip_prefix(step))
            .find_map(|rest| rest.split_whitespace().next().map(str::to_owned))
    };
    assert_eq!(result("dashes").as_deref(), Some("ok"));
    assert_eq!(result("commits").as_deref(), Some("skipped"));

    for base in [&[][..], &[("BASE_SHA", "HEAD")]] {
        let unknown = "1".repeat(40);
        let mut environment = base.to_vec();
        environment.push(("HEAD_SHA", &unknown));
        let out = repository.check("commits", &environment);
        assert_eq!(out.status.code(), Some(1));
        assert!(text(&out).contains("there is no commit"), "{}", text(&out));
    }
}

/// The tests may run from a hook, and git tells its hooks where they belong.
#[test]
fn a_test_started_by_a_hook_stays_in_its_own_repository() {
    let other = Repository::new();
    let head = other.commit("before");
    let out = Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", "a_dash_in_a_commit_message_is_found"])
        .env("GIT_DIR", other.path().join(".git"))
        .env("GIT_WORK_TREE", other.path())
        .output()
        .expect("run one test");
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("1 passed"), "{}", text(&out));
    assert_eq!(other.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(other.git(&["for-each-ref"]).lines().count(), 1);
}

#[test]
fn a_step_that_does_not_exist_is_an_error() {
    let repository = Repository::new();
    for step in ["tests", "", "--fast"] {
        let out = repository.check(step, &[]);
        assert_eq!(out.status.code(), Some(2), "{step:?}");
    }
}
