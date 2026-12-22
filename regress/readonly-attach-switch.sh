#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 lets a read-only client do these.

# A read-only client does not change the current window with switch-client or
# attach-session, does not detach others, and gives no environment to the
# session. A control client that makes itself read-only runs no more commands
# that change things.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp) || exit 1
trap 'rm -f "$TMP"' 0 1 15

fail() { echo "$1"; cat "$TMP"; $TMUX kill-server 2>/dev/null; exit 1; }

# The output of a control client that runs the lines of $1.
control()
{
	lines=$1
	shift
	{ printf '%s\n' "$lines"; sleep 1; } | env FOO=client $TMUX -C "$@" >"$TMP" 2>&1
}

window() { $TMUX display-message -p -t s: '#{window_index}'; }

$TMUX new-session -d -s s 'exec sleep 100' || exit 1
$TMUX new-window -d -t s: 'exec sleep 100' || exit 1
$TMUX set-option -g update-environment FOO || exit 1

for cmd in 'switch-client -t s:1' 'attach-session -t s:1' \
    'attach-session -d' 'attach-session -x' 'attach-session -c /'; do
	control "$cmd" attach -r -t s
	grep -q '^client is read-only' "$TMP" || fail "$cmd: not refused"
	[ "$(window)" = 0 ] || fail "$cmd: window changed"
done

control 'switch-client -t s:0' attach -r -t s
grep -q '^client is read-only' "$TMP" && fail "switch to the current window refused"

v=$($TMUX show-environment -t s FOO 2>&1)
[ "$v" != FOO=client ] || fail "environment of a read-only client: $v"

control 'switch-client -r ; rename-session other' attach -t s
grep -q '^client is read-only' "$TMP" || fail "rename after -r: not refused"
$TMUX has-session -t =s || fail "session renamed"

$TMUX kill-server 2>/dev/null
exit 0
