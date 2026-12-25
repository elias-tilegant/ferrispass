#!/usr/bin/env python3
"""Print the Rust libraries that are linked into FerrisPass, with their licenses.

    scripts/library-list.py > Licenses/libraries.json

Licenses, Software by others in "About FerrisPass" shows this list, and the
licenses ask for their texts to travel with every copy. It asks cargo which
crates the app is made of on a Mac: no build scripts, no macros, no tests. The
texts are the files that lie in each crate. Many crates share one, so each text
is there once:

    {"libraries": [{"name": "aead", "version": "0.5.2",
                    "license": "MIT OR Apache-2.0", "texts": [0, 1]}],
     "texts": ["..."]}

A crate without the text of a license gets the one its license has, with the names
of its authors. When there is no such text here either, this fails and says for
which crate, so that no release leaves one out. Needs cargo and rustc.
"""

import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TARGET = "aarch64-apple-darwin"
APP = "ferrispass"

# The app reads so much (MOST_BYTES in src/about/libraries.rs).
MOST_BYTES = 4 * 1024 * 1024

A_TEXT = re.compile(
    r"(licen[sc]e|copying|copyright|notice|unlicense|patents)([-_.][\w.-]*)?", re.I
)
NO_TEXT = (".rs", ".svg", ".html", ".toml", ".json")
# What lies there is about files that are not part of the app.
NOT_LINKED = re.compile(r"(.*[-_])?(tests?|testdata|benches|examples|scripts|fuzz|docs?)")

# The shortest license has 660 letters. A file with fewer only names one.
A_WHOLE_ONE = 600

# For crates without such a file. The first one that a license allows is taken.
STANDARD = ("MIT", "Apache-2.0")


def cargo(*arguments):
    command = ["cargo", *arguments, "--locked"]
    done = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=False)
    if done.returncode != 0:
        sys.exit(f"✗ {' '.join(command)} failed")
    return done.stdout.decode("utf-8")


def linked():
    """Name and version of every crate in the app."""
    tree = cargo(
        "tree", "--package", APP, "--target", TARGET, "--edges", "normal,no-proc-macro",
        "--prefix", "none", "--no-dedupe", "--format", "{p}",
    )  # fmt: skip
    crates = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    return {(name, version.removeprefix("v")) for name, version in crates if name != APP}


def files(package):
    """The license files of a crate, the ones at its top first."""
    folder = os.path.dirname(package["manifest_path"])
    found = set()
    for path, folders, names in os.walk(folder):
        folders[:] = [one for one in folders if not NOT_LINKED.fullmatch(one)]
        for name in names:
            if A_TEXT.fullmatch(name) and not name.lower().endswith(NO_TEXT):
                found.add(os.path.join(path, name))
    if package["license_file"]:
        named = os.path.normpath(os.path.join(folder, package["license_file"]))
        if os.path.isfile(named):
            found.add(named)
    return sorted(found, key=lambda path: (path.count(os.sep), path))


def read(path):
    with open(path, encoding="utf-8", errors="replace") as file:
        # Some are written as a comment.
        lines = [re.sub(r"^// ?", "", line).rstrip() for line in file.read().splitlines()]
    return "\n".join(lines).strip("\n")


def shown(package):
    """The version as the app shows it. What cargo takes from a repository has a
    number that says nothing, so that is the commit."""
    source, _, commit = (package["source"] or "").partition("#")
    return commit[:7] if source.startswith("git+") and commit else package["version"]


def standard(name, license, authors):
    """The text a license has, for a crate that does not bring one."""
    allowed = re.split(r"\s+OR\s+|/", license.strip("()"))
    allowed = [one.strip() for one in allowed]
    for known in STANDARD:
        if known in allowed:
            text = read(os.path.join(ROOT, "scripts", "licenses", f"{known}.txt"))
            people = [re.sub(r"\s*<[^>]*>", "", author) for author in authors]
            return text.replace("{authors}", ", ".join(people) or f"The authors of {name}")
    sys.exit(
        f"✗ {name} has no license file, and scripts/licenses/ has no text for "
        f"{license or 'a crate without a license'}."
    )


def rust():
    """The standard library is linked into every Rust program."""
    said = subprocess.run(["rustc", "--version"], cwd=ROOT, stdout=subprocess.PIPE, check=True)
    version = said.stdout.decode("utf-8").split()[1]
    return ("Rust standard library", version, "MIT OR Apache-2.0", ["The Rust Project Contributors"])


def main():
    metadata = json.loads(
        cargo("metadata", "--format-version", "1", "--filter-platform", TARGET)
    )
    packages = {(one["name"], one["version"]): one for one in metadata["packages"]}
    texts, libraries = {}, []

    def add(name, version, license, found):
        numbers = [texts.setdefault(text, len(texts)) for text in dict.fromkeys(found)]
        libraries.append(
            {"name": name, "version": version, "license": license, "texts": numbers}
        )

    for name, version in sorted(linked(), key=lambda one: (one[0].lower(), one[1])):
        package = packages[(name, version)]
        license = (package["license"] or "").replace("/", " OR ")
        license = " ".join(license.split())
        found = [text for text in map(read, files(package)) if text]
        if not any(len(text) >= A_WHOLE_ONE for text in found):
            found.append(standard(name, license, package["authors"]))
        add(name, shown(package), license, found)
    name, version, license, authors = rust()
    add(name, version, license, [standard(name, license, authors)])
    libraries.sort(key=lambda one: one["name"].lower())

    out = json.dumps(
        {"libraries": libraries, "texts": list(texts)}, ensure_ascii=False, separators=(",", ":")
    )
    if len(out.encode("utf-8")) > MOST_BYTES:
        sys.exit(f"✗ the list is longer than the {MOST_BYTES} bytes the app reads")
    print(out)


if __name__ == "__main__":
    main()
