#!/bin/sh

# The text of a pane status line (pane-border-format) that has bytes that are
# not valid UTF-8 (the bytes \200 and \351) is drawn as tmux 3.8 draws it: a
# byte that is not a character is left out. It does not become the replacement
# character. The line is read from the screen of the outer server that runs the
# client.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s a -x 60 -y 8 cat || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"
$TMUX set -g pane-border-status top || fail "set pane-border-status failed"
$TMUX set -g pane-border-format 'pb#{@bad}z' || fail "set pane-border-format failed"
$TMUX2 new-session -d -s o -x 60 -y 8 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set status failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
CL=$($TMUX list-clients -F '#{client_name}')

# text: the part of the pane status line from "pb" to "z".
text() { $TMUX2 capture-pane -p -t o | sed -n 's/.*\(pb[^z]*z\).*/\1/p' | head -1; }

# check NAME BYTES WANT: set the bytes and wait until the line shows WANT.
check()
{
	$TMUX set -g @bad "x$2y" || fail "$1: set failed"
	$TMUX refresh-client -t "$CL" || fail "$1: refresh-client failed"
	n=0
	while [ "$(text)" != "$3" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the line is '$(text)', want '$3'"
		sleep 0.1
	done
}

check "ascii" "a" "pbxayz"
check "200" "$(printf '\200')" "pbxyz"
check "351" "$(printf '\351')" "pbxyz"

stop_server $TMUX2 || fail "the outer server does not stop"
stop_server $TMUX || fail "the server does not stop"
exit 0
