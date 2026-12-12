#!/bin/sh

# A terminal that has the Bidi capability gets the isolate characters around
# the vertical border cells (U+2069 before and U+2066 after a run of them) when
# the client draws a border, and a terminal without it gets none. The bytes
# are those that the client writes to its terminal, read with pipe-pane.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -u -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
RAW=$DIR/raw

cleanup()
{
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup EXIT

fail() { echo "$1"; exit 1; }

START=$(printf '\342\201\246')
END=$(printf '\342\201\251')
LINE=$(printf '\342\224\202')

# run NAME BIDI: the client draws the borders of two panes; BIDI is yes if the
# terminal has the capability. The raw bytes of the draw are in $RAW.
run()
{
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	: >"$RAW"
	$TMUX new -d -x81 -y21 "cat" || fail "$1: new-session failed"
	$TMUX split-window -h "cat" || fail "$1: split-window failed"
	$TMUX set -g status off || fail "$1: set status failed"
	[ "$2" = yes ] && { $TMUX set -s terminal-overrides 'xterm-256color:Bidi=\E[x' ||
		fail "$1: set terminal-overrides failed"; }
	$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" ||
		fail "$1: outer new-session failed"
	n=0
	until [ -n "$($TMUX list-clients 2>/dev/null)" ]; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1: the client did not attach"
		sleep 0.1
	done
	# The bytes that the client writes from now on.
	$TMUX2 pipe-pane "cat >>$RAW" || fail "$1: pipe-pane failed"
	n=0
	until LC_ALL=C grep -q "$LINE" "$RAW"; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1: no border drawn"
		# Moving to the other pane draws the borders again.
		$TMUX select-pane -t 0 2>/dev/null
		$TMUX select-pane -t 1 2>/dev/null
		sleep 0.1
	done
}

run "with Bidi" yes
LC_ALL=C grep -q "$END" "$RAW" || fail "with Bidi: no end isolate"
LC_ALL=C grep -q "$START" "$RAW" || fail "with Bidi: no start isolate"

run "without Bidi" no
LC_ALL=C grep -q "$END" "$RAW" && fail "without Bidi: an end isolate"
LC_ALL=C grep -q "$START" "$RAW" && fail "without Bidi: a start isolate"

exit 0
