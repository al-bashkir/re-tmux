#!/bin/sh

# A # in a pane title, a pane path or a window name set by an escape sequence
# from a program in the pane is changed to _, so that it cannot start a format
# such as #(command). (tmux 3.7 64e83caf04; /usr/bin/tmux 3.8 changes this
# with later commits, see deferred-tests.md.)

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check $got $expected $what
check() { [ "$1" = "$2" ] || fail "$3: '$1' (wanted '$2')"; }

$TMUX new -d -x40 -y10 -s s1 -n w1 'sleep 100' || exit 1
$TMUX set -g allow-set-title on || exit 1
$TMUX set -g allow-rename on || exit 1

tty=$($TMUX display -p '#{pane_tty}')
printf '\033]2;u#u\007\033]7;/tmp/d#d\007\033kk#k\033\\' >"$tty"
i=0
while [ $i -lt 50 ]; do
	got=$($TMUX display -p '#{pane_title} #{pane_path} #W')
	[ "$got" = "u_u /tmp/d_d k_k" ] && break
	sleep 0.1
	i=$((i + 1))
done
check "$got" "u_u /tmp/d_d k_k" "title, path and window name"

# A title set by a command is not changed.
$TMUX select-pane -T 't#t' || exit 1
check "$($TMUX display -p '#{pane_title}')" 't#t' "select-pane -T"

$TMUX kill-server 2>/dev/null
exit 0
