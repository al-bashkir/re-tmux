#!/bin/sh

# The hooks of renames, titles, active panes, exits and pane modes get the old
# and new values as formats (tmux d29aa12117 "Replace the notification system
# with events"): hook_old_name and hook_new_name, hook_new_title,
# hook_old_pane and hook_new_pane, hook_exit_status and hook_exit_success,
# hook_previous_mode, hook_current_mode and hook_mode_entered.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# wait_for OPTION WANT: wait until the user option has the value.
wait_for() {
	i=0
	while [ $i -lt 50 ]; do
		got=$($TMUX show -gv "$1" 2>/dev/null)
		[ "$got" = "$2" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "$1: expected '$2' but got '$got'"
}
# hook EVENT OPTION FORMAT: the hook sets the option to the format.
hook() { $TMUX set-hook -g "$1" "set -gF $2 \"$3\"" || fail "set-hook $1"; }

$TMUX new -d -x40 -y10 -s main 'sleep 100' || exit 1
$TMUX set -g allow-set-title on || exit 1
$TMUX set -g remain-on-exit on || exit 1

hook session-renamed @session '#{hook_old_name}>#{hook_new_name}'
$TMUX rename-session -t main two || fail "rename-session"
wait_for @session main'>'two

hook window-renamed @window '#{hook_old_name}>#{hook_new_name}'
$TMUX new-window -d -n old 'sleep 100' || fail "new-window"
$TMUX rename-window -t two:old new || fail "rename-window"
wait_for @window old'>'new

# The second pane becomes the active pane: the old pane is the first one.
$TMUX split-window -d -t two:0 'sleep 100' || fail "split-window"
p0=$($TMUX display-message -p -t two:0.0 '#{pane_id}')
p1=$($TMUX display-message -p -t two:0.1 '#{pane_id}')
hook window-pane-changed @active '#{hook_old_pane}>#{hook_new_pane}/#{hook_pane}'
$TMUX select-pane -t "$p1" || fail "select-pane"
wait_for @active "$p0>$p1/$p1"

hook pane-title-changed @title '#{hook_new_title}'
$TMUX select-pane -t "$p1" -T selected || fail "select-pane -T"
wait_for @title selected
tty=$($TMUX display-message -p -t "$p1" '#{pane_tty}')
printf '\033]2;fromosc\007' >"$tty"
wait_for @title fromosc

hook pane-mode-changed @mode '#{hook_previous_mode}>#{hook_current_mode}/#{hook_mode_entered}'
$TMUX copy-mode -t "$p1" || fail "copy-mode"
wait_for @mode '>copy-mode/1'
$TMUX send-keys -t "$p1" -X cancel || fail "cancel"
wait_for @mode 'copy-mode>/0'

# remain-on-exit is on, so the pane dies with its exit status.
hook pane-died @died '#{hook_exit_status}/#{hook_exit_success}'
$TMUX new-window -d 'exit 3' || fail "new-window exit"
wait_for @died 3/0
$TMUX new-window -d 'exit 0' || fail "new-window exit 0"
wait_for @died 0/1

$TMUX kill-server 2>/dev/null
exit 0
