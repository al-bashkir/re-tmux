#!/bin/sh

# new-pane and split-window create a pane and take -s, -S and -R for the pane
# styles and -k and -m for what happens when the program in the pane exits.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

for cmd in new-pane split-window; do
	# The command is in the list of commands.
	$TMUX list-commands | grep -q "^$cmd " || fail "$cmd: not listed"

	# Each command has a window of its own, so there is always space.
	win=$($TMUX new-window -d -P -F '#{window_id}' 'sleep 100') || fail "new-window"

	id=$($TMUX $cmd -d -t "$win" -P -F '#{pane_id}' -s 'bg=red' -S 'fg=green' \
	    -R 'fg=blue' -m 'gone #{pane_id}' 'sleep 100') || fail "$cmd: failed"
	[ "$($TMUX list-panes -t "$win" | wc -l)" = 2 ] || fail "$cmd: no new pane"

	[ "$($TMUX show -pv -t "$id" window-style)" = "bg=red" ] || fail "$cmd: window-style"
	[ "$($TMUX show -pv -t "$id" window-active-style)" = "bg=red" ] ||
	    fail "$cmd: window-active-style"
	# The border styles are window options until tmux 3.8 makes them pane
	# options, so they are not shown for the pane before that.
	case "$($TMUX show -pv -t "$id" pane-active-border-style)" in
	""|"fg=green") ;;
	*) fail "$cmd: pane-active-border-style" ;;
	esac
	case "$($TMUX show -pv -t "$id" pane-border-style)" in
	""|"fg=blue") ;;
	*) fail "$cmd: pane-border-style" ;;
	esac
	# -m turns on remain-on-exit with the key option and sets the message.
	[ "$($TMUX show -pv -t "$id" remain-on-exit)" = "key" ] || fail "$cmd: remain-on-exit"
	[ "$($TMUX show -pv -t "$id" remain-on-exit-format)" = "gone #{pane_id}" ] ||
	    fail "$cmd: remain-on-exit-format"

	# -k alone also turns on remain-on-exit with the key option.
	win=$($TMUX new-window -d -P -F '#{window_id}' 'sleep 100') || fail "new-window"
	id=$($TMUX $cmd -d -t "$win" -P -F '#{pane_id}' -k 'sleep 100') || fail "$cmd -k: failed"
	[ "$($TMUX show -pv -t "$id" remain-on-exit)" = "key" ] || fail "$cmd -k: remain-on-exit"

	# Without the flags the options are not set on the pane (tmux 3.8 makes
	# a floating pane with new-pane, which stays after it exits).
	[ $cmd = split-window ] || continue
	win=$($TMUX new-window -d -P -F '#{window_id}' 'sleep 100') || fail "new-window"
	id=$($TMUX $cmd -d -t "$win" -P -F '#{pane_id}' 'sleep 100') || fail "$cmd plain: failed"
	[ -z "$($TMUX show -pv -t "$id" remain-on-exit)" ] || fail "$cmd plain: remain-on-exit"
done

# A bad size is an error that names the geometry.
[ "$($TMUX split-window -d -l abc 2>&1)" = "invalid tiled geometry invalid" ] ||
	fail "bad size: $($TMUX split-window -d -l abc 2>&1)"
[ "$($TMUX split-window -d -p 200 2>&1)" = "invalid tiled geometry too large" ] ||
	fail "bad percentage: $($TMUX split-window -d -p 200 2>&1)"

# A percentage is a part of the pane that is split.
win=$($TMUX new-window -d -P -F '#{window_id}' 'sleep 100') || fail "new-window"
h=$($TMUX split-window -d -t "$win" -p 50 -P -F '#{pane_height}') || fail "-p 50"
[ "$h" -ge 9 ] && [ "$h" -le 13 ] || fail "-p 50 gave a pane of $h lines"

$TMUX kill-server 2>/dev/null
exit 0
