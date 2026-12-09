#!/bin/sh

# The fill character of a window (fill-character) that starts with a byte that
# is not valid UTF-8 (the bytes \200 and \351) is drawn as tmux 3.8 draws it:
# the byte is left out, and the next character is the fill. It does not become
# the replacement character. The cells outside of the window are read from the
# screen of the outer server that runs the client.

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

$TMUX new-session -d -s a -x 60 -y 10 cat || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"
$TMUX2 new-session -d -s o -x 60 -y 10 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set status failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
CL=$($TMUX list-clients -F '#{client_name}')

# The window is smaller than the client, so the cells outside of it show the
# fill character.
$TMUX set -g window-size manual || fail "set window-size failed"
$TMUX resize-window -t a -x 20 -y 5 || fail "resize-window failed"

# text: the last row of the outer pane, which is outside of the window.
text() { $TMUX2 capture-pane -p -t o | sed -n '10p' | sed -e 's/ *$//'; }

# check NAME BYTES WANT: set the fill character and wait until the row shows
# WANT.
check()
{
	$TMUX set -g fill-character "$2" || fail "$1: set failed"
	$TMUX refresh-client -t "$CL" || fail "$1: refresh-client failed"
	n=0
	while [ "$(text)" != "$3" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the row is '$(text)', want '$3'"
		sleep 0.1
	done
}

row=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx
check "ascii" "x" "$row"
check "200" "$(printf '\200x')" "$row"
check "351" "$(printf '\351x')" "$row"

stop_server $TMUX2 || fail "the outer server does not stop"
stop_server $TMUX || fail "the server does not stop"
exit 0
