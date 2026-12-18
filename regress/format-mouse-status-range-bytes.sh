#!/bin/sh

# #{mouse_status_range} of a click on a user range has the bytes of the name of
# the range as they are, also when they are not valid UTF-8 (the bytes \200 and
# \351), as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
# -u: the client takes UTF-8 whatever the environment says.
TMUX="$TEST_TMUX -u -Ltest -f/dev/null"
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

# The status line is the last line (line 10) of the client.
$TMUX new-session -d -s s1 -x 40 -y 10 sleep 100 || fail "new-session failed"
$TMUX set -g mouse on || fail "set mouse failed"
$TMUX set -g status on || fail "set status failed"
# Clicks that come quickly one after the other are double and triple clicks.
for key in MouseDown1Status DoubleClick1Status TripleClick1Status; do
	$TMUX bind -n $key set -gF @hit '#{mouse_status_range}' || fail "bind-key failed"
done
$TMUX2 new-session -d -x 40 -y 10 "env TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

C=$($TMUX list-clients -F '#{client_name}')

# check NAME BYTES: click on a range of the status line that has this name.
check()
{
	$TMUX set -g status-format[0] "#[range=user|$2]hello#[norange]" || fail "$1: set failed"
	$TMUX set -g @hit none || fail "$1: set @hit failed"
	# The ranges of the status line are those of its last redraw.
	$TMUX refresh-client -S -t "$C" || fail "$1: refresh-client failed"
	# A click, as SGR sequences, to the client that runs in the outer server.
	$TMUX2 send-keys -l "$(printf '\033[<0;2;10M\033[<0;2;10m')" || fail "$1: send-keys failed"
	n=0
	while [ "$($TMUX show -gv @hit)" = "none" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the click did not arrive"
		sleep 0.1
	done
	got=$($TMUX show -gv @hit | od -An -v -tx1 | tr -d ' \n')
	want=$(printf '%s\n' "$2" | od -An -v -tx1 | tr -d ' \n')
	[ "$got" = "$want" ] || fail "$1: got '$got', want '$want'"
}

check "ascii" "$(printf 'xy')"
check "200" "$(printf 'x\200y')"
check "351" "$(printf 'x\351y')"

$TMUX2 kill-server 2>/dev/null
stop_server $TMUX || fail "the server does not stop"
exit 0
