#!/bin/sh

# display-panes-format with bytes that are not valid UTF-8 (the bytes \200 and
# \351) is drawn as tmux 3.8 draws it: a byte that is not a character is left
# out, it does not become the replacement character.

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

$TMUX new-session -d -s a -x 60 -y 5 cat || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"
$TMUX2 new-session -d -s o -x 60 -y 5 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set status failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

# text: the first row of the outer pane with no space at the start and the end.
text() { $TMUX2 capture-pane -p -t o | sed -n '1p' | sed -e 's/^ *//' -e 's/ *$//'; }

# check NAME WANT BYTES: display-panes-format is F and BYTES, and the first row
# shows WANT (wait at most 5 s).
check()
{
	$TMUX set -g display-panes-format "F$3" || fail "$1: set display-panes-format failed"
	$TMUX display-panes -d 0 || fail "$1: display-panes failed"
	n=0
	while [ "$(text)" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the first row is '$(text)', want '$2'"
		sleep 0.1
	done
	$TMUX2 send-keys -t o Escape
	n=0
	while [ -n "$(text)" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: display-panes did not close"
		sleep 0.1
	done
}

check "ascii" "Fxay" "$(printf 'xay')"
check "200" "Fxy" "$(printf 'x\200y')"
check "351" "Fxy" "$(printf 'x\351y')"
check "351 at the end" "Fxy" "$(printf 'xy\351')"

stop_server $TMUX2 || fail "the outer server does not stop"
stop_server $TMUX || fail "the server does not stop"
exit 0
