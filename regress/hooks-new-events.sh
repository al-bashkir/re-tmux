#!/bin/sh

# The hooks that tmux d29aa12117 "Replace the notification system with events"
# adds: pane-created, pane-resized, pane-mode-entered, pane-mode-exited,
# pane-prompt-opened, pane-prompt-closed, window-zoomed, window-unzoomed and
# marked-pane-changed. The zoom hooks run before window-layout-changed, and
# the mode hooks before pane-mode-changed.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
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
# hook EVENT COMMAND: run the command for the event.
hook() { $TMUX set-hook -g "$1" "$2" || fail "set-hook $1"; }

$TMUX new -d -x60 -y20 -s s 'sleep 100' || exit 1
$TMUX set -s escape-time 0 || exit 1

# A new pane has its command, path and flags; a respawned pane is marked.
hook pane-created 'set -gF @created "#{hook_pane_command}/#{hook_created_empty}#{hook_created_respawn}/#{hook_pane_current_path}"'
$TMUX new-window -d -c /tmp 'sleep 99' || fail "new-window"
wait_for @created '"sleep 99"/00//tmp'
$TMUX respawn-pane -k -t s:1 'sleep 98' || fail "respawn-pane"
wait_for @created '"sleep 98"/01//tmp'

# The zoom hooks run before window-layout-changed.
$TMUX split-window -d -t s:0 'sleep 100' || fail "split-window"
$TMUX set -g @zoom '' || fail "set @zoom"
hook window-zoomed 'set -ga @zoom Z'
hook window-unzoomed 'set -ga @zoom U'
hook window-layout-changed 'set -ga @zoom L'
$TMUX resize-pane -Z -t s:0.0 || fail "zoom"
wait_for @zoom ZL
$TMUX resize-pane -Z -t s:0.0 || fail "unzoom"
wait_for @zoom ZLUL
$TMUX set-hook -ug window-layout-changed

# A resize has the old and the new size of the pane.
p0=$($TMUX display-message -p -t s:0.0 '#{pane_id}')
h0=$($TMUX display-message -p -t s:0.0 '#{pane_height}')
hook pane-resized "if -F '#{==:#{hook_pane},$p0}' \"set -gF @resized '#{hook_old_width}x#{hook_old_height}>#{hook_width}x#{hook_height}'\""
$TMUX resize-pane -t s:0.0 -y 5 || fail "resize-pane"
wait_for @resized "60x$h0>60x5"

# The mode hooks run before pane-mode-changed.
$TMUX set -g @mode '' || fail "set @mode"
hook pane-mode-entered 'set -ga @mode E'
hook pane-mode-exited 'set -ga @mode X'
hook pane-mode-changed 'set -ga @mode C'
$TMUX copy-mode -t s:0.0 || fail "copy-mode"
wait_for @mode EC
$TMUX send-keys -t s:0.0 -X cancel || fail "cancel"
wait_for @mode ECXC

# The marked pane: the pane and the pane that was marked before.
p1=$($TMUX display-message -p -t s:0.1 '#{pane_id}')
hook marked-pane-changed 'set -gF @marked "#{hook_marked}/#{hook_pane}/#{hook_old_pane}"'
$TMUX select-pane -m -t s:0.0 || fail "select-pane -m"
wait_for @marked "1/$p0/"
$TMUX select-pane -m -t s:0.1 || fail "select-pane -m again"
wait_for @marked "1/$p1/$p0"
$TMUX select-pane -M || fail "select-pane -M"
wait_for @marked "0/$p1/$p1"

# The prompt of a pane has its type.
hook pane-prompt-opened 'set -gF @prompt "opened #{hook_prompt_type}"'
hook pane-prompt-closed 'set -gF @prompt "closed #{hook_prompt_type}"'
$TMUX2 new -d -x60 -y20 "env TERM=xterm-256color $TMUX attach" || fail "attach"
sleep 1
$TMUX command-prompt -P -b -p '>' 'true' || fail "command-prompt -P"
wait_for @prompt 'opened command'
$TMUX2 send-keys Escape
wait_for @prompt 'closed command'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
