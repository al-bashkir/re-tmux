#!/bin/sh

# link-window and move-window: the "index in use: N" and "same index: N"
# errors, -k that replaces the window at the index (and selects the new one
# unless -d is given), the error for two sessions of the same session group,
# a link into a group, and the marked pane that goes with the window when the
# window is linked or moved (it is lost when the window goes to another
# session, and when -k replaces the marked window).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# wins SESSION: index:name:active:linked of each window.
wins()
{
	$TMUX list-windows -t "$1" -F '#{window_index}:#{window_name}:#{window_active}:#{window_linked}' | tr '\n' ' '
}

# expect NAME GOT EXPECTED
expect() { [ "$2" = "$3" ] || fail "$1: got '$2', expected '$3'"; }

# err NAME EXPECTED COMMAND...: the command fails with this text.
err()
{
	n=$1
	e=$2
	shift 2
	got=$($TMUX "$@" 2>&1) && fail "$n: succeeded"
	expect "$n" "$got" "$e"
}

# marked: the target of the marked pane (empty if there is none).
marked()
{
	$TMUX display-message -p -t '~' '#{session_name}:#{window_index}:#{window_name}' 2>&1
}

$TMUX new -d -s a -n a0 'sleep 1000' || exit 1
$TMUX neww -d -t a:1 -n a1 'sleep 1000' || exit 1
$TMUX neww -d -t a:2 -n a2 'sleep 1000' || exit 1
$TMUX new -d -s b -n b0 'sleep 1000' || exit 1
$TMUX neww -d -t b:1 -n b1 'sleep 1000' || exit 1

# A used index is refused without -k.
err "used index" "index in use: 0" link-window -s a:0 -t b:0
err "used index 1" "index in use: 1" link-window -s a:1 -t b:1
expect "after the errors" "$(wins b)" "0:b0:1:0 1:b1:0:0 "

# A free index: the new window is current.
$TMUX link-window -s a:1 -t b:5 || fail "link a:1 b:5"
expect "free index" "$(wins b)" "0:b0:0:0 1:b1:0:0 5:a1:1:1 "
expect "source" "$(wins a)" "0:a0:1:0 1:a1:0:1 2:a2:0:0 "

# The window at the index is the window to link: an error, also with -k.
err "same index" "same index: 5" link-window -s a:1 -t b:5
err "same index -k" "same index: 5" link-window -k -s a:1 -t b:5

# -k replaces the current window, and the new one is current. The window
# that is replaced is gone (it had one link).
$TMUX select-window -t b:0 || fail "select-window"
$TMUX link-window -k -s a:2 -t b:0 || fail "link -k a:2 b:0"
expect "-k current" "$(wins b)" "0:a2:1:1 1:b1:0:0 5:a1:0:1 "
expect "windows of b" "$($TMUX list-windows -a -F '#{window_name}' | sort | tr '\n' ' ')" "a0 a1 a1 a2 a2 b1 "

# -k with -d onto a window that is not current: the current window stays.
$TMUX link-window -d -k -s a:0 -t b:1 || fail "link -d -k a:0 b:1"
expect "-d -k" "$(wins b)" "0:a2:1:1 1:a0:0:1 5:a1:0:1 "
# -k without -d onto a window that is not current: the new one is current.
$TMUX link-window -k -s a:1 -t b:1 || fail "link -k a:1 b:1"
expect "-k not current" "$(wins b)" "0:a2:0:1 1:a1:1:1 5:a1:0:1 "
expect "windows of b at the end" "$($TMUX list-windows -a -F '#{window_name}' | sort | tr '\n' ' ')" "a0 a1 a1 a1 a2 a2 "

# No index: the first free index from base-index.
$TMUX set -g base-index 7 || exit 1
$TMUX link-window -s a:0 -t b || fail "link a:0 b"
expect "no index" "$(wins b)" "0:a2:0:1 1:a1:0:1 5:a1:0:1 7:a0:1:1 "
$TMUX set -g base-index 0 || exit 1

# Sessions of one group: the error for link-window and move-window. A link
# inside one session of the group, and from another session, shows in both.
$TMUX new -d -s g1 -n g10 'sleep 1000' || exit 1
$TMUX new -d -s g2 -t g1 || exit 1
err "grouped link" "sessions are grouped" link-window -s g1:0 -t g2:3
err "grouped move" "sessions are grouped" move-window -s g1:0 -t g2:3
expect "group after the errors" "$(wins g1)$(wins g2)" "0:g10:1:1 0:g10:1:1 "
$TMUX link-window -s a:0 -t g1:4 || fail "link a:0 g1:4"
expect "group g1" "$(wins g1)" "0:g10:0:1 4:a0:1:1 "
expect "group g2" "$(wins g2)" "0:g10:1:1 4:a0:0:1 "
$TMUX link-window -d -s g1:4 -t g1:6 || fail "link g1:4 g1:6"
expect "group same session" "$(wins g1)$(wins g2)" "0:g10:0:1 4:a0:1:1 6:a0:0:1 0:g10:1:1 4:a0:0:1 6:a0:0:1 "

# The marked pane goes with the window.
$TMUX kill-session -t g1 || exit 1
$TMUX select-pane -m -t a:1 || exit 1
expect "marked" "$(marked)" "a:1:a1"
$TMUX link-window -d -s a:1 -t a:6 || fail "link a:1 a:6"
expect "marked after link" "$(marked)" "a:6:a1"
$TMUX move-window -s a:6 -t a:9 || fail "move a:6 a:9"
expect "marked after move" "$(marked)" "a:9:a1"
# To another session: the mark is lost, and it is back when the window comes back.
$TMUX move-window -s a:9 -t b:3 || fail "move a:9 b:3"
case $(marked) in a:*) fail "marked in another session: '$(marked)'" ;; esac
$TMUX move-window -s b:3 -t a:9 || fail "move b:3 a:9"
expect "marked back" "$(marked)" "a:9:a1"
# -k that replaces the marked window.
$TMUX select-pane -m -t a:2 || exit 1
expect "marked a:2" "$(marked)" "a:2:a2"
$TMUX move-window -k -s a:0 -t a:2 || fail "move -k a:0 a:2"
case $(marked) in a:*) fail "marked after -k: '$(marked)'" ;; esac
expect "windows of a" "$(wins a)" "1:a1:0:1 2:a0:1:1 9:a1:0:1 "

$TMUX kill-server 2>/dev/null
exit 0
