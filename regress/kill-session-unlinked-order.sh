#!/bin/sh

# The windows of a killed session are unlinked one at a time from the root of
# the tree that holds them (each time the root of the tree that is left), not
# in index order. The window-unlinked hooks and the %unlinked-window-close
# lines of a control client come in that order, and so a hook or a plugin can
# see it. Three tree
# shapes: windows made in index order (5 and 8 of them), and windows made,
# killed and made again. The expected orders are the ones of tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestKSUO$$ -f/dev/null"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp -d)
IN=$TMP/in
OUT=$TMP/out
PID=
cleanup()
{
	exec 3>&- 2>/dev/null
	[ -n "$PID" ] && kill "$PID" 2>/dev/null
	$TMUX kill-server 2>/dev/null
	rm -rf "$TMP"
}
trap cleanup 0 1 15

fail() { echo "$1" >&2; exit 1; }

# wait_lines N: wait until the control client got N unlinked-window-close lines.
wait_lines()
{
	i=0
	while [ $i -lt 100 ]; do
		[ "$(grep -c '^%unlinked-window-close ' "$OUT")" -ge "$1" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "control client: less than $1 unlinked-window-close lines"
}

# check NAME COUNT EXPECTED: kill session NAME (COUNT windows) and compare the
# window indexes of the hooks with EXPECTED, and the window ids of the control
# lines with the window ids of the hooks.
check()
{
	$TMUX set -g @log '' || fail "reset"
	$TMUX kill-session -t "$1" || fail "kill-session $1"
	got=$($TMUX show -gv @log) || fail "show @log"
	ids=$(echo "$got" | tr ' ' '\n' | sed -n 's/^[0-9]*:\(@[0-9]*\)$/\1/p' | tr '\n' ' ')
	idx=$(echo "$got" | tr ' ' '\n' | sed -n 's/^\([0-9]*\):@[0-9]*$/\1/p' | tr '\n' ' ')
	[ "$idx" = "$3" ] || fail "$1: hook order '$idx', expected '$3'"
	total=$((total + $2))
	wait_lines "$total"
	cids=$(grep '^%unlinked-window-close ' "$OUT" | tail -n "$2" | sed 's/^%unlinked-window-close //' | tr '\n' ' ')
	[ "$cids" = "$ids" ] || fail "$1: control order '$cids', hook ids '$ids'"
}

mkwin() { $TMUX neww -d -t "$1:$2" 'sleep 1000' || fail "new-window $1:$2"; }

$TMUX new -d -x80 -y24 -s keep 'sleep 1000' || exit 1
$TMUX new -d -s ctl 'sleep 1000' || exit 1
$TMUX set-hook -g window-unlinked \
	'set -gF @log "#{@log}#{hook_window_index}:#{hook_window} "' || exit 1

mkfifo "$IN" || exit 1
: >"$OUT"
$TMUX -C attach -t ctl <"$IN" >"$OUT" 2>&1 &
PID=$!
exec 3>"$IN"
# The client is attached when the server has a control client.
i=0
until [ "$($TMUX list-clients -F '#{client_control_mode}')" = 1 ]; do
	i=$((i + 1))
	[ $i -lt 100 ] || fail "control client did not attach"
	sleep 0.1
done

total=0

# 5 windows made in index order.
$TMUX new -d -s a 'sleep 1000' || exit 1
for i in 1 2 3 4; do mkwin a $i; done
check a 5 '1 2 3 4 0 '

# 8 windows made in index order.
$TMUX new -d -s b 'sleep 1000' || exit 1
for i in 1 2 3 4 5 6 7; do mkwin b $i; done
check b 8 '3 4 5 6 1 2 7 0 '

# 7 windows made, 3 killed, 3 made again (two in the gaps, one far above).
$TMUX new -d -s c 'sleep 1000' || exit 1
for i in 1 2 3 4 5 6; do mkwin c $i; done
for i in 1 3 5; do $TMUX kill-window -t c:$i || fail "kill-window c:$i"; done
mkwin c 1
mkwin c 3
mkwin c 9
check c 7 '2 3 4 6 1 9 0 '

$TMUX has-session -t keep || fail "the server lost the session keep"
exit 0
