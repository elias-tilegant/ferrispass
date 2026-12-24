#!/usr/bin/env bash
#
# Prints what FerrisPass says about its last versions, for the signed
# update.json: the files in news/ up to VERSION, newest first, as one JSON
# array. An installed app shows them on the page about an update that is there.
# It takes the ones between its own version and the new one, so somebody who
# skipped a version also hears of a security hole that one has closed.
#
#   scripts/news-for-update.sh VERSION
#
# Fails for a release without words. They cannot be added after the tag. A
# test build, a version with a hyphen, may be without.
set -euo pipefail

VERSION="${1:?usage: news-for-update.sh VERSION}"
NEWS="$(cd "$(dirname "$0")/.." && pwd)/news"
RELEASE="${VERSION%%[-+]*}"

if ! command -v jq >/dev/null 2>&1; then
    echo "✗ jq is required to read news/" >&2
    exit 1
fi
if [[ "${VERSION}" != *-* && ! -f "${NEWS}/${RELEASE}.json" ]]; then
    echo "✗ ${VERSION} has no words: news/${RELEASE}.json is missing." >&2
    echo "  news/README.md says how to write them." >&2
    exit 1
fi

# The app reads no more than twelve (MOST in src/news/words.rs).
jq -s --arg release "${RELEASE}" '
    def order: split(".") | map(tonumber);
    map(select((.version | order) <= ($release | order)))
    | sort_by(.version | order) | reverse | .[0:12]
' "${NEWS}"/*.json
