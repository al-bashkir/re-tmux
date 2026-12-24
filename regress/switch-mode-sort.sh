#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 has no switch-mode -O and -r.

PATH=/bin:/usr/bin
TERM=screen
LANG=C.UTF-8

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc
$TMUX kill-server 2>/dev/null
# The outer server shows what the client of the inner one draws.
OUTER="$TEST_TMUX -f/dev/null -Ltest2"
$OUTER kill-server 2>/dev/null

cleanup() { $OUTER kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; }
fail() { echo "$1"; cleanup; exit 1; }

# Is the first line of the list the wanted one?
first() { $OUTER capture-pane -p -t0 | head -1 | grep -q "^ORDER $1 *\$"; }

check()
{
	want=$1
	shift
	$TMUX switch-mode -w -tfoo:0.0 -F 'ORDER #{window_name}' "$@" || exit 1
	wait_until first "$want" ||
		fail "$*: first row '$($OUTER capture-pane -p -t0 | head -1)', expected $want"
	$TMUX send-keys -tfoo:0.0 Escape || exit 1
	wait_for_output 0 $TMUX display-message -p -tfoo:0.0 '#{pane_in_mode}' ||
		fail "mode not closed"
}

$TMUX new-session -d -sfoo -nmain -x80 -y20 'exec sleep 100' || exit 1
$TMUX new-window -d -nzzz 'exec sleep 100' || exit 1
$TMUX new-window -d -naaa 'exec sleep 100' || exit 1
$TMUX set -g status off || exit 1
$OUTER new -d -x80 -y20 "$TMUX attach" || exit 1
wait_for_clients 1 $TMUX || fail "no client"

check aaa
check aaa -O name
check main -O index
check zzz -O name -r
check aaa -O index -r

v=$($TMUX switch-mode -tfoo:0.0 -O bad 2>&1) && fail "bad order accepted"
[ "$v" = "invalid sort order" ] || fail "bad order: $v"

cleanup
exit 0
