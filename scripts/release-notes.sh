#!/usr/bin/env bash
#
# Prints the notes of a release: the hand-written note and under it the list
# that git-cliff has made of the commits. It is what the release page and the
# signed update.json say, so an installed app shows it before an update.
#
#   scripts/release-notes.sh NOTE LIST
#
# Without the file NOTE it prints the list alone. A note with the line
#
#   <!-- without the list -->
#
# stands alone, with the link to all changes under it. That is for a release
# whose list is so long that nobody would read it.
#
# Nobody can change the notes after the tag. So it fails for a note with any
# other comment, which can be a typo in that line, and for one that says
# nothing.
set -euo pipefail

NOTE="${1:?usage: release-notes.sh NOTE LIST}"
LIST="${2:?usage: release-notes.sh NOTE LIST}"
ALONE='<!-- without the list -->'

stop() {
  echo "✗ $1" >&2
  exit 1
}

[ -f "$LIST" ] && [ -s "$LIST" ] || stop "there is no list $LIST"
if [ ! -e "$NOTE" ]; then
  cat "$LIST"
  exit 0
fi

# Without the line breaks at the end, however many the file has.
TEXT="$(grep -vxF -- "$ALONE" "$NOTE" || true)"
case "$TEXT" in
  *'<!'* | *'-->'*) stop "$NOTE has a comment that is not \"$ALONE\"" ;;
  *[![:space:]]*) ;;
  *) stop "$NOTE says nothing" ;;
esac

printf '%s\n\n' "$TEXT"
if grep -qxF -- "$ALONE" "$NOTE"; then
  # The first version of all has nothing to compare it with, and then grep
  # ends with 1. More than that is an error.
  grep -- '^\*\*Full Changelog\*\*: ' "$LIST" || [ $? -eq 1 ]
else
  cat "$LIST"
fi
