#!/bin/sh

# STATE OF 3.7 d339ab51eb (tmux 3.8 allows # again, see deferred-tests.md):
# a # in a window name, a pane title, a pane path or a session name is
# changed to _ (a session name also loses : and .), so that a name cannot
# start a format such as #(command).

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

$TMUX rename-window 'a#b' || exit 1
check "$($TMUX display -p '#W')" a_b "rename-window"
$TMUX new-window -d -n 'n#m' 'sleep 100' || exit 1
check "$($TMUX list-windows -F '#W' | tail -1)" n_m "new-window -n"
$TMUX rename-session 'x#y:z.w' || exit 1
check "$($TMUX display -p '#S')" x_y_z_w "rename-session"
$TMUX new-session -d -s 'p#q:r.s' 'sleep 100' || exit 1
check "$($TMUX list-sessions -F '#S' | sort | paste -sd,)" "p_q_r_s,x_y_z_w" "new-session -s"

# An escape sequence from a program in the pane.
tty=$($TMUX display -p -t x_y_z_w:w1 '#{pane_tty}')
printf '\033]2;t#t\007\033]7;/tmp/d#d\007' >"$tty"
i=0
while [ $i -lt 50 ]; do
	got=$($TMUX display -p -t x_y_z_w: '#{pane_title} #{pane_path}')
	[ "$got" = "t_t /tmp/d_d" ] && break
	sleep 0.1
	i=$((i + 1))
done
check "$got" "t_t /tmp/d_d" "title and path"

$TMUX kill-server 2>/dev/null
exit 0
