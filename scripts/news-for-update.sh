#!/usr/bin/env bash
#
# Prints what FerrisPass says about its versions, for the signed update.json:
# the last twelve files in news/ up to VERSION, newest first, as one JSON
# array. An installed app shows them on the page about an update that is there.
# It takes the ones between its own version and the new one, so somebody who
# skipped a version also hears of a security hole that one has closed.
#
# Of the versions before those twelve it takes the ones that close a security
# hole or leave something to do, with nothing but that. Nobody is so far behind
# that they would not hear of it.
#
#   scripts/news-for-update.sh VERSION
#
# Fails for a release without words. They cannot be added after the tag. A
# test build, a version with a hyphen, may be without. Also fails when a file
# is about another version than its name says, and when there is more than an
# installed app reads.
set -euo pipefail

VERSION="${1:?usage: news-for-update.sh VERSION}"
NEWS="$(cd "$(dirname "$0")/.." && pwd)/news"
RELEASE="${VERSION%%[-+]*}"

# So many versions are read by the app (RELEASES in src/news/words.rs).
MOST_VERSIONS=60
# The app reads a manifest of 256 KiB at most, and the release notes may have
# half of it (.github/workflows/release.yml).
MOST_BYTES=$((64 * 1024))

if ! command -v jq >/dev/null 2>&1; then
    echo "✗ jq is required to read news/" >&2
    exit 1
fi
# What is behind a "+" says nothing about whether it is a test build.
if [[ "${VERSION%%+*}" != *-* && ! -f "${NEWS}/${RELEASE}.json" ]]; then
    echo "✗ ${VERSION} has no words: news/${RELEASE}.json is missing." >&2
    echo "  news/README.md says how to write them." >&2
    exit 1
fi

# A copy of an older file would leave a release without words of its own.
WRONG="$(jq -r 'select(.version != (input_filename | split("/") | last | rtrimstr(".json")))
    | "\(input_filename) says it is about \(.version)"' "${NEWS}"/*.json)"
if [ -n "${WRONG}" ]; then
    echo "✗ A file in news/ has the name of another version:" >&2
    echo "${WRONG}" >&2
    exit 1
fi

WORDS="$(jq -s --arg release "${RELEASE}" '
    def order: split(".") | map(tonumber);
    map(select((.version | order) <= ($release | order)))
    | sort_by(.version | order) | reverse
    | .[0:12] + (.[12:]
        | map({version, security, to_do: (.to_do | select(length > 0) // null)}
            | select(.security or .to_do)
            | with_entries(select(.value))))
' "${NEWS}"/*.json)"

COUNT="$(jq length <<<"${WORDS}")"
BYTES="$(printf '%s\n' "${WORDS}" | wc -c | tr -d '[:space:]')"
if [ "${COUNT}" -gt "${MOST_VERSIONS}" ] || [ "${BYTES}" -gt "${MOST_BYTES}" ]; then
    echo "✗ Too many words for update.json: ${COUNT} versions with ${BYTES} bytes." >&2
    echo "  An installed app reads ${MOST_VERSIONS} versions, and they may have ${MOST_BYTES} bytes." >&2
    echo "  Shorten the texts of the oldest versions in news/." >&2
    exit 1
fi
printf '%s\n' "${WORDS}"
