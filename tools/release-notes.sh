#!/bin/sh
# usage: sh tools/release-notes.sh TAG
# Print the section of CHANGELOG.md for TAG (vX.Y.Z): the release notes. Fail if
# TAG is not vX.Y.Z, if Cargo.toml has another version, or if the section is
# missing or empty. The release workflow and the release skill run it.
TAG=${1:?usage: release-notes.sh TAG}
DIR=$(dirname "$0")/..
V=${TAG#v}
fail() { echo "release-notes: $*" >&2; exit 1; }

printf '%s\n' "$TAG" | grep -qxE 'v[0-9]+\.[0-9]+\.[0-9]+' || fail "$TAG is not vX.Y.Z"
CARGO=$(sed -n 's/^version *= *"\(.*\)"$/\1/p' "$DIR/Cargo.toml" | head -1)
[ "$CARGO" = "$V" ] || fail "Cargo.toml has version $CARGO, not $V"
# The section starts at "## X.Y.Z" (a date may follow) and ends at the next "## ".
NOTES=$(awk -v v="$V" '/^## /{ if (on) exit; on = ($2 == v); next } on' "$DIR/CHANGELOG.md" | sed '/./,$!d')
[ -n "$NOTES" ] || fail "CHANGELOG.md has no section ## $V, or it is empty"
printf '%s\n' "$NOTES"
