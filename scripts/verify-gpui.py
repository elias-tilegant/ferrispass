#!/usr/bin/env python3
"""Checks where GPUI and GPUI Kit come from. Run it on every bump of them.

    scripts/verify-gpui.py [--root <repository>] [--work <empty folder>]

Every archive of theirs is the one Cargo.lock names, holds what the commit of
its release holds, and is built with the manifest of that commit. The archives
are read as they are, and nothing out of them is built or run. Only `cargo tree`
may unpack one, into cargo's own folder. `docs/release-process.md` says what to
do on a bump.

Needs git, cargo and Python 3.11 (the one of Xcode is 3.9), the archives
(scripts/fetch-crates.sh gets them) and the network for the commits on GitHub.
Leaves with 0 when all of it holds, with 1 when something does not, and with 2
when it could not look.
"""

import argparse
import glob
import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tarfile
import tempfile
import tomllib

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"

# ---- What somebody has read. Only a bump that was looked at changes this. ----

# Repository: the tag of the release, its commit, the crates out of it.
RELEASES = {
    "zed-industries/gpui": (
        "v0.3.0",
        "531fd5df2f7fb9c6f8406f885c5254dfa5755ba9",
        """
        gpui gpui-macros gpui_bench_metrics gpui_derive_refineable gpui_http_client
        gpui_platform gpui_platform_apple gpui_platform_ios gpui_platform_linux
        gpui_platform_macos gpui_platform_web gpui_platform_windows gpui_refineable
        gpui_renderer_d3d11 gpui_renderer_wgpu gpui_scheduler gpui_shared_string
        gpui_sum_tree gpui_util
        """,
    ),
    "longbridge/gpui-kit": (
        "v1.1.0",
        "69b14e8f8481e4e675b179c38dfff33e29b304f5",
        "gpui-base gpui-component gpui-component-macros gpui-kit-assets",
    ),
    # Forks by Zed. They have no tag for what was published.
    "zed-industries/font-kit": (
        None,
        "3fa4954c9f545461fe428b84daf7a344847515e6",
        "zed-font-kit",
    ),
    "zed-industries/scap": (
        None,
        "3bcd0c3bd2719917860d54d231f54d3f7b812f80",
        "zed-scap",
    ),
}

# These name no commit. The checksum is that of the archive somebody has read,
# and the files are compared with the commit they were taken from, except the
# ones that differ there.
READ_BY_HAND = {
    # `gpui-component` and `gpui-base` derive with it. Every macro goes through
    # a function that does nothing as long as our manifest does not name
    # `gpui-kit`, and that is checked below.
    "gpui-pre-macros": {
        "checksum": "75d0e322cf805ccb7863004917281eb636dbf56d5645a3367cf384dd4f494f7c",
        "repository": "zed-industries/zed",
        "commit": "344bcda06a42124147911e689684d48a8853ef6b",
        "folder": "crates/gpui_macros",
        "differ": {"Cargo.toml", "src/gpui_macros.rs", "src/gpui_pre_facade_paths.rs"},
    },
}

# It ships a Cargo.lock that decides what its build script makes cargo fetch and
# out of which `gpui` it makes the header of its shaders, see
# scripts/fetch-crates.sh.
SHIPS_A_LOCK = "gpui_platform_apple"

# They stand in the lock because of a feature nobody turns on.
NEVER_BUILT = {
    "cpal",
    "gpui-fast",
    "gpui-fast-macros",
    "gpui-fast-scheduler",
    "gpui-kit",
    "gpui-shell",
    "gpui-webview",
    "objc2-speech",
}
FEATURES_OFF = {
    "gpui": {"hot-reload", "inspector"},
    "gpui-base": {"inspector"},
    "gpui-component": {
        "driver", "driver-in-release", "inspector", "speech", "tree-sitter", "webview",
    },  # fmt: skip
    "gpui-pre-macros": {"inspector"},
}

# -----------------------------------------------------------------------------

THEIRS = re.compile(r"gpui([-_].*)?|zed[-_].*")
KINDS = ("dependencies", "build-dependencies", "dev-dependencies")

# Compared as they stand. The code of a crate can read most of them with `env!`,
# as CARGO_PKG_*.
AS_THEY_STAND = {
    "authors", "description", "homepage", "license", "links", "metadata", "repository",
    "rust-version",
}  # fmt: skip
# Every table and every key a manifest may have. What decides which code cargo
# compiles and how is compared with the commit.
COMPARED = {
    "manifest": {"package", "lib", "features", "target", *KINDS},
    "package": {"name", "version", "edition", "build", "autolib", "resolver", *AS_THEY_STAND},
    "lib": {"name", "path", "crate-type", "proc-macro"},
    "target": {*KINDS},
    "dependency": {"version", "features", "optional", "default-features", "package"},
}
# The rest decides nothing about a crate somebody else depends on: cargo builds
# only its library, and lets no lint stop that. `readme` is a path that cargo
# rewrites, and the file is compared. Anything that is in neither list is a fault
# until somebody has looked at what it does.
DECIDES_NOTHING = {
    "manifest": {"bin", "example", "test", "bench", "lints"},
    "package": {
        "categories", "documentation", "keywords", "readme", "exclude", "publish",
        "autobins", "autoexamples", "autotests", "autobenches",
    },  # fmt: skip
    "lib": {"doctest", "test"},
}
# cargo writes them out when it publishes, so they are only in the commit.
WRITTEN_OUT = {"dependency": {"path", "workspace"}}

faults = []


def fault(where, what):
    faults.append(f"{where}: {what}")
    print(f"✗ {where}: {what}")


def cannot_look(why):
    print(f"cannot look: {why}", file=sys.stderr)
    sys.exit(1 if faults else 2)


def run(*command):
    # git would take settings and folders of the caller from there.
    others = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
    env = {
        **others,
        "GIT_CONFIG_GLOBAL": "/dev/null",
        "GIT_CONFIG_SYSTEM": "/dev/null",
        "GIT_TERMINAL_PROMPT": "0",
    }
    done = subprocess.run(command, env=env, capture_output=True, check=False)
    if done.returncode != 0:
        why = done.stderr.decode(errors="replace").strip()[-300:]
        cannot_look(f"{' '.join(command[:4])}: {why}")
    return done.stdout


class Commit:
    """The files of a commit by their ids. Only those that are read are fetched."""

    def __init__(self, work, repository, commit, tag):
        self.commit = commit
        self.folder = tempfile.mkdtemp(dir=work)
        url = f"https://github.com/{repository}.git"
        run("git", "init", "-q", self.folder)
        self.git("remote", "add", "origin", url)
        self.git("fetch", "-q", "--depth=1", "--filter=blob:none", "origin", commit)
        if tag and tagged(url, tag) != commit:
            fault(repository, f"the tag {tag} is another commit now")
        self.manifest = tomllib.loads(self.text("Cargo.toml"))
        self.files = {}
        for line in self.git("ls-tree", "-r", "-z", commit).decode().split("\0"):
            if line:
                about, path = line.split("\t", 1)
                mode, _, blob = about.split()
                self.files[path] = (mode, blob)

    def git(self, *command):
        return run("git", "-C", self.folder, *command)

    def text(self, path):
        return self.git("cat-file", "blob", f"{self.commit}:{path}").decode()

    def id_of(self, path):
        """A link stands for the file it leads to, as it does in the archive."""
        for _ in range(5):
            mode, blob = self.files.get(path, (None, None))
            if mode != "120000":
                return blob
            path = os.path.normpath(os.path.join(os.path.dirname(path), self.text(path)))
        return None


def tagged(url, tag):
    """The commit of a tag. One with a text of its own has it on the last line."""
    found = run("git", "ls-remote", url, f"refs/tags/{tag}", f"refs/tags/{tag}^{{}}")
    lines = found.decode().split("\n")
    return next((line.split("\t")[0] for line in reversed(lines) if line), None)


def as_git_names_it(content):
    return hashlib.sha1(b"blob %d\0" % len(content) + content).hexdigest()


def archive_of(package, caches):
    file = f"{package['name']}-{package['version']}.crate"
    for cache in caches:
        path = os.path.join(cache, file)
        if os.path.exists(path):
            with open(path, "rb") as archive:
                return archive.read()
    return cannot_look(f"{file} is not there, run scripts/fetch-crates.sh")


def files_in(crate, archive, top):
    """What an archive holds by its path, without unpacking it."""
    found = {}
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as members:
        for member in members:
            if member.isdir():
                continue
            inside = member.name.startswith(top) and ".." not in member.name.split("/")
            path = member.name[len(top) :]
            if not member.isfile() or not inside:
                fault(crate, f"holds {member.name}, which is no file of it")
            elif path in found:
                fault(crate, f"holds {path} twice")
            else:
                found[path] = members.extractfile(member).read()
    return found


def where_it_is_from(package, files):
    """Repository, tag, commit, folder and the files that differ there."""
    name = package["name"]
    crate = f"{name} {package['version']}"
    if name in READ_BY_HAND:
        read = READ_BY_HAND[name]
        if package["checksum"] != read["checksum"]:
            fault(crate, "is not the archive somebody has read")
        return read["repository"], None, read["commit"], read["folder"], read["differ"]
    repository = next(one for one in RELEASES if name in RELEASES[one][2].split())
    tag, commit, _ = RELEASES[repository]
    if ".cargo_vcs_info.json" not in files:
        return fault(crate, "names no commit")
    about = json.loads(files[".cargo_vcs_info.json"])
    if about["git"].get("dirty"):
        fault(crate, "was published with changes nobody has committed")
    if about["git"]["sha1"] != commit:
        return fault(crate, f"names the commit {about['git']['sha1']}")
    return repository, tag, commit, about["path_in_vcs"], set()


def compare_files(crate, files, commit, folder, differ):
    """How many files were compared. cargo writes the three that are left out."""
    under = f"{folder}/" if folder else ""
    compared = 0
    for path, content in sorted(files.items()):
        if path in (".cargo_vcs_info.json", "Cargo.toml", "Cargo.lock"):
            continue
        source = "Cargo.toml" if path == "Cargo.toml.orig" else path
        if source in differ:
            continue
        blob = commit.id_of(under + source)
        if blob is None and source.upper().startswith(("README", "LICENSE")):
            blob = commit.id_of(source)
        compared += 1
        if blob is None:
            fault(crate, f"{path} is not in the commit")
        elif blob != as_git_names_it(content):
            fault(crate, f"{path} is another one in the commit")
    return compared


def tables_of(manifest):
    """Every table of a manifest that has keys of cargo, by its place."""
    yield "manifest", "", manifest
    yield "package", "package.", manifest["package"]
    yield "lib", "lib.", manifest.get("lib", {})
    for name, table in manifest.get("target", {}).items():
        yield "target", f"target.{name}.", table
    for (place, kind, name), spec in dependencies(manifest):
        yield "dependency", f"{place}{kind}.{name}.", spec


def dependencies(manifest):
    places = [("", manifest)]
    places += [(f"target.{name}.", table) for name, table in manifest.get("target", {}).items()]
    for place, table in places:
        for kind in KINDS:
            for name, spec in table.get(kind, {}).items():
                yield (place, kind, name), written_out(spec)


def written_out(spec):
    return {"version": spec} if isinstance(spec, str) else dict(spec)


def not_known(manifest, more):
    """What stands in a manifest and in none of the lists."""
    lists = (COMPARED, DECIDES_NOTHING, more)
    for table, place, keys in tables_of(manifest):
        known = set().union(*(one.get(table, set()) for one in lists))
        yield from (place + key for key in keys if key not in known)


def needs(manifest, workspace):
    """What a manifest needs, with what it takes from its workspace."""
    shared = workspace.get("dependencies", {})
    found = {}
    for key, spec in dependencies(manifest):
        _, kind, name = key
        if spec.pop("workspace", False):
            base = written_out(shared.get(name, {}))
            features = base.get("features", []) + spec.get("features", [])
            spec = {**base, **spec, "features": features}
        # cargo leaves it out when it publishes.
        if kind == "dev-dependencies" and "version" not in spec:
            continue
        found[key] = (
            spec.get("version"),
            sorted(set(spec.get("features", []))),
            bool(spec.get("optional")),
            spec.get("default-features", True),
            spec.get("package", name),
        )
    return found


def what_it_says(manifest, workspace, has_build_script):
    """What decides which code cargo compiles and how, also where the manifest
    says nothing."""
    library = manifest.get("lib", {})
    shared = workspace.get("package", {})
    package = {
        key: shared.get(key) if value == {"workspace": True} else value
        for key, value in manifest["package"].items()
    }
    script = package.get("build", has_build_script)
    has_library = "lib" in manifest or package.get("autolib", True)
    return {
        **needs(manifest, workspace),
        **{("feature", name): on for name, on in manifest.get("features", {}).items()},
        "package": (package["name"], package["version"]),
        "build script": "build.rs" if script is True else script,
        "library": library.get("path", "src/lib.rs") if has_library else None,
        "name": library.get("name", package["name"].replace("-", "_")),
        "kind": library.get("crate-type", ["lib"]),
        "macro": library.get("proc-macro", False),
        "edition": package.get("edition", "2015"),
        # cargo publishes the one of the workspace. It counts for SHIPS_A_LOCK,
        # which runs cargo on its own manifest.
        "resolver": package.get("resolver", workspace.get("resolver")),
        **{key: package.get(key) for key in AS_THEY_STAND},
    }


def compare_manifests(crate, built, written):
    """cargo writes a manifest of its own into the archive and builds with that
    one. It has to say what the one in the commit says."""
    for key in sorted(set(built) | set(written), key=str):
        if built.get(key) != written.get(key):
            fault(crate, f"is built with {key} {built.get(key)}, in the commit {written.get(key)}")


def check_the_lock_it_ships(crate, package, files, packages):
    """It holds what our own lock does not name, and what both name is one."""
    ours = {(one["name"], one["version"]): one.get("checksum") for one in packages}
    shipped = tomllib.loads(files["Cargo.lock"].decode())["package"]
    for other in shipped:
        id_ = (other["name"], other["version"])
        # The crate itself, as every lock has it.
        if id_ == (package["name"], package["version"]) and "source" not in other:
            continue
        if other.get("source") != CRATES_IO or not other.get("checksum"):
            fault(crate, f"the lock it ships has no checksum for {id_[0]}")
        elif ours.get(id_, other["checksum"]) != other["checksum"]:
            fault(crate, f"the lock it ships has another {' '.join(id_)}")
    gpui = [one["version"] for one in shipped if one["name"] == "gpui"]
    if gpui != [one["version"] for one in packages if one["name"] == "gpui"]:
        fault(crate, f"the lock it ships has gpui {gpui}")


def check_the_list(packages):
    listed = {crate for _, _, crates in RELEASES.values() for crate in crates.split()}
    listed |= set(READ_BY_HAND)
    names = [package["name"] for package in packages]
    for name in sorted(set(names)):
        if name not in listed | NEVER_BUILT:
            fault(name, "nobody has said where it comes from")
        if names.count(name) > 1:
            fault(name, f"stands in the lock {names.count(name)} times")
    for name in sorted(listed - set(names)):
        fault(name, "is on the list and no longer in the lock")
    return [package for package in packages if package["name"] in listed]


def check_archives(listed, packages, caches, work):
    commits, compared = {}, 0
    for package in listed:
        name, version = package["name"], package["version"]
        crate = f"{name} {version}"
        if package.get("source") != CRATES_IO:
            fault(crate, f"does not come from crates.io but from {package.get('source')}")
            continue
        archive = archive_of(package, caches)
        if hashlib.sha256(archive).hexdigest() != package["checksum"]:
            fault(crate, "the archive is not the one of the lock")
            continue
        files = files_in(crate, archive, f"{name}-{version}/")
        origin = where_it_is_from(package, files)
        if origin is None:
            continue
        repository, tag, id_, folder, differ = origin
        if repository not in commits:
            commits[repository] = Commit(work, repository, id_, tag)
        commit = commits[repository]
        compared += compare_files(crate, files, commit, folder, differ)
        if "Cargo.toml.orig" not in files:
            fault(crate, "lacks the manifest as it was written")
            continue
        built, written = (
            tomllib.loads(files[path].decode()) for path in ("Cargo.toml", "Cargo.toml.orig")
        )
        for key in not_known(built, {}):
            fault(crate, f"is built with {key}, which this script does not know")
        for key in not_known(written, WRITTEN_OUT):
            fault(crate, f"has {key} in the commit, which this script does not know")
        script = os.path.join(folder, "build.rs")
        workspace = commit.manifest.get("workspace", {})
        built = what_it_says(built, {}, "build.rs" in files)
        written = what_it_says(written, workspace, script in commit.files)
        if built["package"] != (name, version):
            fault(crate, f"is built as {' '.join(built['package'])}")
        compare_manifests(crate, built, written)
        # The lock in any other archive decides nothing: cargo reads only that
        # of the workspace it builds.
        if name == SHIPS_A_LOCK:
            check_the_lock_it_ships(crate, package, files, packages)
        if built["build script"]:
            print(f"  {crate} has a build script")
    print(f"{compared} files compared with {len(commits)} commits")


def check_what_is_built(root):
    """By cargo tree. `cargo metadata` would also count what only stands in the
    lock."""
    with open(os.path.join(root, "Cargo.toml"), "rb") as manifest:
        ours = needs(tomllib.load(manifest), {})
    if any("gpui-kit" in (key[2], spec[4]) for key, spec in ours.items()):
        fault("Cargo.toml", "names gpui-kit, and every macro is rewritten")
    tree = run(
        "cargo", "tree", "--locked", "--all-features", "--target", "all", "--prefix", "none",
        "--format", "{p}|{f}", "--manifest-path", os.path.join(root, "Cargo.toml"),
    ).decode()  # fmt: skip
    lines = {line.removesuffix(" (*)") for line in tree.split("\n") if "|" in line}
    if not any(line.startswith("gpui v") for line in lines):
        fault("cargo tree", "does not name gpui, so nothing was looked at")
    for line in sorted(lines):
        package, _, features = line.partition("|")
        name = package.split(" ")[0]
        if name in NEVER_BUILT:
            fault(name, "is built now")
        for feature in sorted(FEATURES_OFF.get(name, set()) & set(features.split(","))):
            fault(name, f"the feature {feature} is on")


def main():
    ask = argparse.ArgumentParser(description="Checks where GPUI and GPUI Kit come from.")
    ask.add_argument("--root", default=ROOT, help="the repository, else the one of this script")
    ask.add_argument("--work", help="an empty folder for the commits, else a new one")
    ask.add_argument("--cache", help="a folder with the archives, else the one of cargo")
    args = ask.parse_args()

    cargo_home = os.environ.get("CARGO_HOME") or os.path.expanduser("~/.cargo")
    caches = glob.glob(os.path.join(cargo_home, "registry/cache/index.crates.io-*"))
    if args.cache:
        caches = [args.cache]
    with open(os.path.join(args.root, "Cargo.lock"), "rb") as lock:
        packages = tomllib.load(lock)["package"]

    listed = check_the_list([one for one in packages if THEIRS.fullmatch(one["name"])])
    with tempfile.TemporaryDirectory(prefix="verify-gpui.") as work:
        check_archives(listed, packages, caches, args.work or work)
    check_what_is_built(args.root)
    print(f"{len(faults)} faults" if faults else "all of it holds")
    sys.exit(1 if faults else 0)


main()
