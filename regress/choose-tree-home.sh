#!/bin/sh

# Fails on tmux 3.8 on purpose: the targets of a tree mode have the session ID
# In choose-tree the key H opens the session and the window of the target pane
# and makes that pane the current item, also when all the items are closed.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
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

# Session a has the windows a1, a2 and a3, session b the window b1. Each pane
# has the title x, so that the lines do not hold the host name.
$TMUX new-session -d -s a -x 80 -y 24 -n a1 cat || fail "new-session a failed"
$TMUX new-window -d -t a: -n a2 cat || fail "new-window a2 failed"
$TMUX new-window -d -t a: -n a3 cat || fail "new-window a3 failed"
$TMUX new-session -d -s b -n b1 cat || fail "new-session b failed"
for p in $($TMUX list-panes -a -F '#{pane_id}'); do
	$TMUX select-pane -t "$p" -T x || fail "select-pane failed"
done
$TMUX select-window -t a:1 || fail "select-window failed"
$TMUX set -g status off || fail "set status failed"
$TMUX set -g window-size manual || fail "set window-size failed"
$TMUX set -g @picked '' || fail "set @picked failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
OUTER=$($TMUX2 list-panes -F '#{pane_id}' | head -n 1)
[ -n "$OUTER" ] || fail "no outer pane"

keys() { $TMUX2 send-keys -t "$OUTER" "$@" || fail "send-keys failed"; }

# screen NAME ROW...: wait (at most 5 s) until the first rows of the screen are
# the rows given.
screen()
{
	name=$1
	shift
	want=$(printf '%s\n' "$@")
	n=0
	while [ "$($TMUX2 capture-pane -p -t "$OUTER" | sed -e 's/ *$//' | head -n $#)" != "$want" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$name: the screen is
$($TMUX2 capture-pane -p -t "$OUTER" | sed -e 's/ *$//' | head -n $#)
want
$want"
		sleep 0.1
	done
}

# The target is the pane of the window a2: the tree is closed, and H opens the
# session a and the window a2, and makes the pane current.
$TMUX choose-tree -N -t a:1 "set -g @picked '%%'" || fail "choose-tree failed"
screen "choose-tree" \
	'(0) - a: 3 windows (attached)' \
	'(1) ├─→ - 0: a1-: "x"'
keys M--
screen "M--" \
	'(0) + a: 3 windows (attached)' \
	'(1) + b: 1 windows' \
	''
keys H
screen "H" \
	'(0) - a: 3 windows (attached)' \
	'(1) ├─→ - 0: a1-: "x"' \
	'(2) │   └─→ 0: cat*: "x"' \
	'(3) ├─→ - 1: a2*: "x"' \
	'(4) │   └─→ 0: cat*: "x"' \
	'(5) └─→ - 2: a3: "x"'
keys Enter
n=0
while [ "$($TMUX show -gv @picked)" != '$0:1.%1' ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "picked '$($TMUX show -gv @picked)', want '\$0:1.%1'"
	sleep 0.1
done

exit 0
