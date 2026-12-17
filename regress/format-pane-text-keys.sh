#!/bin/sh

. ./regress-common.inc

# The formats of a pane that are text: the start command and its list, the
# start and current path, the path and title that the program sets, the tty,
# the search string, the key mode, the synchronized flag, the progress bar, the
# tab stops and the colours.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# want NAME EXPECTED FORMAT TARGET: check a format of a pane.
want() {
	got=$($TMUX display -p -t "$4" "$3")
	[ "$got" = "$2" ] || fail "$1: '$got', expected '$2'"
}

# wait_for NAME EXPECTED FORMAT TARGET: like want, but wait for the value.
wait_for() {
	n=0
	while [ "$($TMUX display -p -t "$4" "$3")" != "$2" ]; do
		[ $n -lt 100 ] || fail "$1: '$($TMUX display -p -t "$4" "$3")', expected '$2'"
		sleep 0.1
		n=$((n + 1))
	done
}

dir=$(mktemp -d /tmp/format-pane-text.XXXXXX) || exit 1
mkdir "$dir/sub dir"
trap 'rmdir "$dir/sub dir" "$dir" 2>/dev/null' EXIT
$TMUX new -d -x40 -y10 -s main -c "$dir/sub dir" cat || exit 1

want start_command cat '#{pane_start_command}' main:0.0
want start_path "$dir/sub dir" '#{pane_start_path}' main:0.0
wait_for current_command cat '#{pane_current_command}' main:0.0
want current_path "$($TMUX display -p -t main:0.0 '#{pane_current_path}')" '#{pane_current_path}' main:0.0
case $($TMUX display -p -t main:0.0 '#{pane_current_path}') in
*"sub dir") ;;
*) fail "pane_current_path" ;;
esac
want tty "$($TMUX display -p -t main:0.0 '#{pane_tty}')" '#{pane_tty}' main:0.0
case $($TMUX display -p -t main:0.0 '#{pane_tty}') in
/dev/*) ;;
*) fail "pane_tty" ;;
esac
want synchronized 0 '#{pane_synchronized}' main:0.0
want search_string '' '#{pane_search_string}' main:0.0
want key_mode VT10x '#{pane_key_mode}' main:0.0
want mode '' '#{pane_mode}' main:0.0
want progress_state hidden '#{pane_pb_state}' main:0.0
want progress 0 '#{pane_pb_progress}' main:0.0
want path '' '#{pane_path}' main:0.0

# A command with arguments, some with blanks and quotes.
$TMUX new-window -d -t main:1 -- sh -c 'cat' "a b" "c'd" || exit 1
want start_command "sh -c cat \"a b\" \"c'd\"" '#{pane_start_command}' main:1.0
want start_command_list "'sh' '-c' 'cat' 'a b' 'c'\\''d'" '#{pane_start_command_list}' main:1.0

# The path and the title that the program sets.
$TMUX new-window -d -t main:2 "printf '\033]7;file://localhost/tmp/x%%20y\033\\\\\033]2;a title\033\\\\'; cat" || exit 1
wait_for title 'a title' '#{pane_title}' main:2.0
want path 'file://localhost/tmp/x%20y' '#{pane_path}' main:2.0

# The progress bar.
$TMUX new-window -d -t main:3 "printf '\033]9;4;1;42\033\\\\'; cat" || exit 1
wait_for progress_state normal '#{pane_pb_state}' main:3.0
want progress 42 '#{pane_pb_progress}' main:3.0
$TMUX new-window -d -t main:4 "printf '\033]9;4;2;7\033\\\\'; cat" || exit 1
wait_for progress_state error '#{pane_pb_state}' main:4.0

# The key mode of the program.
$TMUX set -g extended-keys on || exit 1
$TMUX new-window -d -t main:5 "printf '\033[>4;1m'; cat" || exit 1
wait_for key_mode 'Ext 1' '#{pane_key_mode}' main:5.0
$TMUX new-window -d -t main:6 "printf '\033[>4;2m'; cat" || exit 1
wait_for key_mode 'Ext 2' '#{pane_key_mode}' main:6.0

# The synchronized panes option.
$TMUX set -w -t main:0 synchronize-panes on || exit 1
want synchronized 1 '#{pane_synchronized}' main:0.0
want synchronized_other 0 '#{pane_synchronized}' main:1.0

# The mode, and the search string.
$TMUX send-keys -t main:0.0 'hello world' Enter || exit 1
$TMUX copy-mode -t main:0.0 || exit 1
want mode copy-mode '#{pane_mode}' main:0.0
$TMUX send-keys -t main:0.0 -X search-backward world || exit 1
wait_for search_string world '#{pane_search_string}' main:0.0
$TMUX send-keys -t main:0.0 -X cancel || exit 1
want mode '' '#{pane_mode}' main:0.0

# The tab stops and the colours.
$TMUX new-window -d -t main:7 "printf '\033[3g\033[1;5H\033H\033[1;10H\033H'; cat" || exit 1
wait_for tabs '4,9' '#{pane_tabs}' main:7.0
$TMUX set -w -t main:0 window-style 'fg=red,bg=blue' || exit 1
want fg red '#{pane_fg}' main:0.0
want bg blue '#{pane_bg}' main:0.0
want fg_default default '#{pane_fg}' main:1.0

stop_server $TMUX
exit 0
