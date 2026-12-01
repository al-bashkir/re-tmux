#!/bin/sh

# The time modifier takes r: #{t/r:x} is the time since x (or until it) as
# -2d3h, +1h1m, -2m5s. Two units at most, and the second only if it is not 0.
# This is tmux bf2e078ecf. /usr/bin/tmux 3.8 fails it on purpose: 34a6a9d3a1
# drops the sign and gives nothing for a time in the future.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1

# chk offset glob: the time now+offset seconds is shown as a text that matches glob.
chk() {
	now=$(date +%s)
	$TMUX set -g @t $((now + $1)) || exit 1
	got=$($TMUX display-message -p '#{t/r:@t}')
	case "$got" in
	$2) ;;
	*) fail "offset $1: got '$got', want '$2'" ;;
	esac
}

chk -30 '-3[0-9]s'
chk 30 '+[23][0-9]s'
chk -3705 '-1h1m'
chk 3700 '+1h1m'
chk -7230 '-2h'
chk -$((2 * 86400 + 3 * 3600 + 100)) '-2d3h'
chk -$((3 * 86400 + 100)) '-3d'
chk 262900 '+3d1h'

# 0 is not a time, and a key that has no value is empty.
$TMUX set -g @t 0 || exit 1
[ -z "$($TMUX display-message -p '#{t/r:@t}')" ] || fail "0 is not empty"
[ -z "$($TMUX display-message -p '#{t/r:@nothing}')" ] || fail "unset is not empty"

# p wins over r.
now=$(date +%s)
$TMUX set -g @t $((now - 7230)) || exit 1
[ "$($TMUX display-message -p '#{t/pr:@t}')" = "$($TMUX display-message -p '#{t/p:@t}')" ] ||
	fail "p does not win"

$TMUX kill-server 2>/dev/null
exit 0
