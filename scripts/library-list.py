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

What a crate says about its license is read as an expression: of "MIT OR
Apache-2.0" one text is enough, of "Apache-2.0 AND ISC" both have to be there.
Which license a file has the text of is seen by sentences out of that license. A
text that is not in the crate, and not above it in the repository it comes from,
is taken from `scripts/licenses/` with the names of the authors, and this says for
which crate. When there is none either, or something cannot be read, it fails and
names the crate, so that no release leaves one out. Needs cargo and rustc.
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

# "LICENSE", "LICENSE-MIT.md", "LICENSE.MIT", "MIT_LICENSE", "Apache-2.0-LICENSE".
# Better one too many than one that is missed, for then our text takes the place of
# theirs.
NAMED = r"(.*[-_. ])?({})\d*([-_. ].*)?"
A_LICENSE = re.compile(NAMED.format("licen[sc]es?|copying|unlicense"), re.I)
# These go along, but they are not the license.
BESIDE_IT = re.compile(NAMED.format("copyrights?|notices?|patents|third[-_ ]?party"), re.I)
# A program, a picture or data that is only called so.
NO_TEXT = re.compile(
    r".*\.(rs|cc?|cpp|hh?|hpp|mm?|go|py|m?js|ts|css|sh|rb|java|swift|svg|png|jpe?g|gif|ico"
    r"|webp|pdf|rtf|docx?|html?|xml|json|toml|ya?ml|spdx|csv|lock|hbs|tmpl|patch|conf|cfg)",
    re.I,
)
# What lies there is about files that are not part of the app.
NOT_LINKED = re.compile(r"(.*[-_])?(tests?|testdata|benches|examples|scripts|fuzz|docs?)")

# What the text of each license says, in small letters and on one line. Its title is
# not enough: a file that only says where the license is has that too. Nobody can
# tell whether the text of any other license is there.
SAYS = {
    "0BSD": ["this software for any purpose with or without fee is hereby granted"],
    "Apache-2.0": ["apache license version 2.0, january 2004", "9. accepting warranty"],
    "BSD-2-Clause": ["redistributions in binary form must reproduce the above copyright"],
    "BSD-3-Clause": [
        "redistributions in binary form must reproduce the above copyright",
        "without specific prior written permission",
    ],
    "BSL-1.0": [
        "boost software license - version 1.0",
        "the copyright notices in the software and this entire statement",
    ],
    "bzip2-1.0.6": ["the origin of this software must not be misrepresented", "bzip2"],
    "CC0-1.0": [
        "cc0 1.0 universal",
        "affirmer hereby overtly, fully, permanently, irrevocably and unconditionally waives",
    ],
    "GPL-3.0": [
        "gnu general public license version 3, 29 june 2007",
        "17. interpretation of sections 15 and 16. if the disclaimer of warranty",
    ],
    "ISC": [
        "this software for any purpose with or without fee is hereby granted",
        "provided that the above copyright notice and this permission notice appear",
    ],
    "LLVM-exception": [
        "llvm exceptions to the apache 2.0 license",
        "portions of this software are embedded into an object form",
    ],
    "MIT": [
        "permission is hereby granted, free of charge, to any person obtaining a copy",
        "the above copyright notice and this permission notice",
    ],
    "MIT-0": ["permission is hereby granted, free of charge, to any person obtaining a copy"],
    "MPL-2.0": [
        "mozilla public license version 2.0",
        "10.4. distributing source code form that is incompatible with secondary licenses",
    ],
    "Unicode-3.0": [
        "unicode license v3",
        "this copyright and permission notice appear with all copies",
    ],
    "Unlicense": [
        "this is free and unencumbered software released into the public domain",
        "we make this dedication for the benefit of the public at large",
    ],
    "Zlib": ["this notice may not be removed or altered from any source distribution"],
}

# What it does not say. Some licenses are another one with a condition more, so its
# text would do for both.
SAYS_NOT = {
    "0BSD": ["provided that the above copyright notice"],
    "BSD-2-Clause": ["without specific prior written permission"],
    "BSD-3-Clause": ["all advertising materials mentioning features or use of this software"],
    "MIT-0": ["permission notice"],
}

# Those in `scripts/licenses/`. The first one that is enough is taken.
STANDARD = ("MIT", "Apache-2.0")


def cargo(*arguments):
    command = ["cargo", *arguments, "--locked"]
    done = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=False)
    if done.returncode != 0:
        sys.exit(f"✗ {' '.join(command)} failed")
    return done.stdout.decode("utf-8")


def linked(packages):
    """The packages in the app. cargo tree alone knows which features count, and
    names a package with the place it comes from, if that is not crates.io."""
    tree = cargo(
        "tree", "--package", APP, "--target", TARGET, "--edges", "normal,no-proc-macro",
        "--prefix", "none", "--no-dedupe", "--format", "{p}",
    )  # fmt: skip
    found = {}
    for line in sorted(set(tree.splitlines()) - {""}):
        name, version, *place = line.split(maxsplit=2)
        place = place[0].strip("()") if place else ""
        same = [
            one
            for one in packages
            if one["name"] == name and f"v{one['version']}" == version and is_from(one, place)
        ]
        if len(same) != 1:
            sys.exit(f"✗ cargo tree and cargo metadata do not agree about {line}")
        found[same[0]["id"]] = same[0]
    return [one for one in found.values() if one["name"] != APP]


def is_from(package, place):
    """Whether cargo tree means `package` when it names `place`: nothing for
    crates.io, or a repository with the beginning of a commit, or a folder."""
    source = package["source"]
    if source is None:
        return place == os.path.dirname(package["manifest_path"])
    if not place:
        return source.startswith("registry+https://github.com/rust-lang/crates.io-index")
    return source.partition("+")[2].startswith(place)


def files(package):
    """The files of a crate about its license, the ones at its top first, each
    with whether it can hold the text of one."""
    folder = os.path.dirname(package["manifest_path"])
    found = {}
    for path, folders, names in os.walk(folder):
        folders[:] = [one for one in folders if not NOT_LINKED.fullmatch(one)]
        found.update(about_a_license(path, names))
    if package["license_file"]:
        named = os.path.normpath(os.path.join(folder, package["license_file"]))
        if os.path.isfile(named):
            found[named] = True
    return in_order(found)


def about_a_license(folder, names):
    is_theirs = os.path.basename(folder) == "LICENSES"
    for name in names:
        if NO_TEXT.fullmatch(name):
            continue
        if A_LICENSE.fullmatch(name) or is_theirs:
            yield os.path.join(folder, name), True
        elif BESIDE_IT.fullmatch(name):
            yield os.path.join(folder, name), False


def in_order(found):
    return sorted(found.items(), key=lambda one: (one[0].count(os.sep), one[0]))


def above(package):
    """The same from the folders above a crate, up to the root of the repository it
    was taken out of. A crate from crates.io has none."""
    folder = os.path.dirname(package["manifest_path"])
    if not (package["source"] or "").startswith("git+"):
        return []
    found = {}
    while not os.path.exists(os.path.join(folder, ".git")):
        folder, before = os.path.dirname(folder), folder
        if folder == before:
            sys.exit(f"✗ {package['name']}: no repository around {before}")
        for path in (folder, os.path.join(folder, "LICENSES")):
            if os.path.isdir(path):
                there = [one.name for one in os.scandir(path) if one.is_file()]
                found.update(about_a_license(path, there))
    return in_order(found)


def read(path, name):
    """The text of a file as it is there. `name` is the crate, for what goes wrong."""
    with open(path, "rb") as file:
        raw = file.read()
    try:
        text = raw.decode("utf-8-sig")
    except UnicodeDecodeError:
        text = raw.decode("latin-1")
    # Latin-1 has a sign for every byte. Those that nobody writes say that the file
    # is something else.
    if re.search(r"[\x00-\x08\x0e-\x1f\x7f-\x9f]", text):
        sys.exit(f"✗ {name}: {path} is no text in UTF-8 or Latin-1")
    lines = [line.rstrip() for line in text.splitlines()]
    # Some are written as a comment.
    if all(line.startswith("//") for line in lines if line):
        lines = [re.sub(r"^// ?", "", line) for line in lines]
    return "\n".join(lines).strip("\n")


def shown(package):
    """The version as the app shows it. What cargo takes from a repository has a
    number that says nothing, so that is the commit."""
    source, _, commit = (package["source"] or "").partition("#")
    return commit[:7] if source.startswith("git+") and commit else package["version"]


def parsed(name, license):
    """What a crate says about its license: a name, or ("OR", [..]) or ("AND", [..]).
    AND binds closer than OR. A stroke is an OR from before there were expressions."""
    words = re.findall(r"[()/]|[^\s()/]+", license or "")

    def fail():
        sys.exit(f"✗ {name} has the license {license!r}, which cannot be read")

    def take(*expected):
        return words.pop(0) if words and words[0] in expected else None

    def chain(sign, signs, part):
        parts = [part()]
        while take(*signs):
            parts.append(part())
        return parts[0] if len(parts) == 1 else (sign, parts)

    def any_of():
        return chain("OR", ("OR", "/"), all_of)

    def all_of():
        return chain("AND", ("AND",), one)

    def one():
        if take("("):
            inside = any_of()
            return inside if take(")") else fail()
        if not words or words[0] in ("OR", "AND", "WITH", ")", "/"):
            fail()
        known = [words.pop(0)]
        if take("WITH"):
            known += words[:1] or fail()
            words.pop(0)
        return known[0] if len(known) == 1 else ("AND", known)

    whole = any_of()
    return fail() if words else whole


def is_text_of(license, text):
    license = re.sub(r"(-or-later|-only|\+)$", "", license)
    says, says_not = SAYS.get(license), SAYS_NOT.get(license, [])
    return (
        says is not None
        and all(one in text for one in says)
        and not any(one in text for one in says_not)
    )


def missing(license, texts):
    """Which texts have to be added so that `license` has all it needs. `None` if
    one of them is nowhere."""
    if isinstance(license, str):
        if any(is_text_of(license, text) for text in texts):
            return []
        return [license] if license in STANDARD else None
    sign, parts = license
    each = [missing(part, texts) for part in parts]
    if sign == "AND":
        return None if None in each else list(dict.fromkeys(sum(each, [])))
    ways = [one for one in each if one is not None]
    return min(
        ways, key=lambda way: (len(way), [STANDARD.index(one) for one in way]), default=None
    )


def standard(license, name, authors):
    """The text of a license for a crate that does not bring it. A crate that is new
    in the log of a release may have one that was not found."""
    print(f"  {name}: {license} from scripts/licenses/", file=sys.stderr)
    text = read(os.path.join(ROOT, "scripts", "licenses", f"{license}.txt"), name)
    people = [re.sub(r"\s*<[^>]*>", "", author) for author in authors]
    return text.replace("{authors}", ", ".join(people) or f"The authors of {name}")


def texts_of(package):
    """Everything a crate says about its license, with all the texts that it needs."""
    name = package["name"]
    license = parsed(name, package["license"])
    all_of_it, licenses = [], []

    def take(found):
        for path, can_be_one in found:
            text = read(path, name)
            if text:
                all_of_it.append(text)
            if can_be_one:
                licenses.append(" ".join(text.lower().split()))

    take(files(package))
    if missing(license, licenses) != []:
        take(above(package))
    to_add = missing(license, licenses)
    if to_add is None:
        sys.exit(
            f"✗ {name} has no text for its license {package['license']} that SAYS in "
            f"{os.path.basename(__file__)} knows, and scripts/licenses/ has none either."
        )
    all_of_it += [standard(one, name, package["authors"]) for one in to_add]
    return list(dict.fromkeys(all_of_it))


def rust():
    """The standard library is linked into every Rust program."""
    said = subprocess.run(["rustc", "--version"], cwd=ROOT, stdout=subprocess.PIPE, check=True)
    return {
        "name": "Rust standard library",
        "version": said.stdout.decode("utf-8").split()[1],
        "license": "MIT OR Apache-2.0",
        "source": None,
        "authors": ["The Rust Project Contributors"],
    }


def main():
    metadata = json.loads(
        cargo("metadata", "--format-version", "1", "--filter-platform", TARGET)
    )
    texts, libraries = {}, []

    def add(package, found):
        numbers = [texts.setdefault(text, len(texts)) for text in found]
        license = " ".join(package["license"].replace("/", " OR ").split())
        libraries.append(
            {
                "name": package["name"],
                "version": shown(package),
                "license": license,
                "texts": numbers,
            }
        )

    for package in linked(metadata["packages"]):
        add(package, texts_of(package))
    itself = rust()
    add(itself, [standard("MIT", itself["name"], itself["authors"])])
    libraries.sort(key=lambda one: (one["name"].lower(), one["version"]))

    out = json.dumps(
        {"libraries": libraries, "texts": list(texts)}, ensure_ascii=False, separators=(",", ":")
    )
    if len(out.encode("utf-8")) > MOST_BYTES:
        sys.exit(f"✗ the list is longer than the {MOST_BYTES} bytes the app reads")
    print(out)


if __name__ == "__main__":
    main()
