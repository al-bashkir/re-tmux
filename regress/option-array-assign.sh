#!/bin/sh

# A list that is set on an array option with no key is split at the separators of the
# option. Each part goes to the first key that is free; a part that is empty is skipped. A part
# that is not valid stops the list with an error, and the parts before it stay.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
want() {
	[ "$2" = "$3" ] || fail "$1: '$2', not '$3'"
}

$TMUX new -d -x80 -y24 cat || exit 1

# Parts, and the empty parts that are skipped.
$TMUX set -s user-keys 'a,,b,c,' || fail "assign"
want "parts" "$($TMUX show -s user-keys | tr '\n' ';')" "user-keys[0] a;user-keys[1] b;user-keys[2] c;"

# A list with no -a replaces the items; with -a it goes to the free keys.
$TMUX set -s user-keys 'x,y' || fail "assign again"
want "replace" "$($TMUX show -s user-keys | tr '\n' ';')" "user-keys[0] x;user-keys[1] y;"
$TMUX set -su user-keys[0] || fail "unset 0"
$TMUX set -sa user-keys 'p,q' || fail "assign -a"
want "free keys" "$($TMUX show -s user-keys | tr '\n' ';')" "user-keys[0] p;user-keys[1] y;user-keys[2] q;"

# An empty list adds nothing, and without -a it clears the items.
$TMUX set -sa user-keys '' || fail "assign empty -a"
want "empty -a" "$($TMUX show -sv user-keys | tr '\n' ';')" "p;y;q;"
$TMUX set -s user-keys '' || fail "assign empty"
want "empty" "$($TMUX show -s user-keys)" "user-keys"

# A part that is not a colour stops the list; the parts before it stay.
out=$($TMUX set -wg pane-colours 'red,nonsense,blue' 2>&1)
want "bad colour" "$out" "bad colour: nonsense"
want "kept" "$($TMUX show -wg pane-colours | tr '\n' ';')" "pane-colours[0] red;"
$TMUX set -wga pane-colours 'green' || fail "colour -a"
want "colour -a" "$($TMUX show -wg pane-colours | tr '\n' ';')" "pane-colours[0] red;pane-colours[1] green;"
$TMUX set -wgu pane-colours || fail "unset colours"

$TMUX kill-server 2>/dev/null
exit 0
