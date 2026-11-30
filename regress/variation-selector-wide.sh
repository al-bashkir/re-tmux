#!/bin/sh

# A variation selector 16 after a narrow character makes it wide, unless the
# option variation-selector-always-wide is off.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# The cursor column after U+263A, U+FE0F and "X".
cursor() {
	$TMUX respawn-pane -k "printf '\\342\\230\\272\\357\\270\\217X'; cat" || exit 1
	sleep 0.5
	$TMUX display -p '#{cursor_x}'
}

LC_ALL=C.UTF-8 $TMUX new -d -x20 -y5 cat || exit 1
[ "$($TMUX show -sv variation-selector-always-wide)" = on ] || \
	fail "default: $($TMUX show -sv variation-selector-always-wide)"
[ "$(cursor)" = 3 ] || fail "on: $(cursor)"

$TMUX set -s variation-selector-always-wide off || exit 1
[ "$(cursor)" = 2 ] || fail "off: $(cursor)"

$TMUX kill-server 2>/dev/null
exit 0
