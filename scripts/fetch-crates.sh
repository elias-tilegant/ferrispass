#!/usr/bin/env bash
# Fetches every crate the build needs. After it the build runs without a
# network, see scripts/without-network.sh.
#
# `cargo fetch --locked` gets the crates of our Cargo.lock. One build script
# wants more: gpui_platform_apple makes the header of its shaders from the
# source of gpui, and asks `cargo metadata` in its own folder where that is.
# cargo answers once it has the crates of the Cargo.lock that gpui_platform_apple
# ships, some of them in other versions than ours. Without this script it would
# get them during the build. None of them is built. They are held as ours are:
# that Cargo.lock has a checksum for each, and our own has the checksum of the
# archive it lies in.
#
#   scripts/fetch-crates.sh

set -euo pipefail

cd "$(dirname "$0")/.."

cargo fetch --locked

manifest="$(cargo metadata --locked --offline --format-version 1 | python3 -I -c '
import json, sys
found = [package["manifest_path"] for package in json.load(sys.stdin)["packages"]
         if package["name"] == "gpui_platform_apple"]
if len(found) != 1:
    sys.exit(f"expected one gpui_platform_apple, found {len(found)}")
print(found[0])')"

# The question its build script asks. --locked, so that cargo takes nothing the
# shipped Cargo.lock does not name.
cargo metadata --locked --format-version 1 --manifest-path "${manifest}" > /dev/null
