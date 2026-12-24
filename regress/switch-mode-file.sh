#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 has no switch-mode -f.

# switch-mode -f shows the lines of a file. Empty lines are left out, -r turns
# the order around, and the command of the chosen line gets the line.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc
$TMUX kill-server 2>/dev/null
# The outer server shows what the client of the inner one draws.
OUTER="$TEST_TMUX -f/dev/null -Ltest2"
$OUTER kill-server 2>/dev/null

DIR=$(mktemp -d) || exit 1
cleanup()
{
	$OUTER kill-server 2>/dev/null
	$TMUX kill-server 2>/dev/null
	rm -f "$DIR/list" "$DIR/binary"
	rmdir "$DIR"
}
fail() { echo "$1"; cleanup; exit 1; }

screen() { $OUTER capture-pane -p -t0; }
# The rows of the list, without the padding, joined with "|".
rows() { screen | sed -n '1,3p' | sed 's/ *$//' | tr '\n' '|'; }
rows_are() { [ "$(rows)" = "$1" ]; }
closed() { [ "$($TMUX display-message -p -t s:0.0 '#{pane_in_mode}')" = 0 ]; }

printf 'alpha\n\nbeta #{session_name}\ngamma' >"$DIR/list"
printf 'a\0b\n' >"$DIR/binary"

$TMUX new-session -d -s s -x80 -y20 'exec sleep 100' || exit 1
$TMUX set -g status off || exit 1
$OUTER new -d -x80 -y20 "$TMUX attach" || exit 1
wait_for_clients 1 $TMUX || fail "no client"

$TMUX switch-mode -t s:0.0 -f "$DIR/list" \
    'set -F @picked "%%:#{switch_item}"' || fail "switch-mode -f"
wait_until rows_are 'alpha|beta #{session_name}|gamma|' ||
	fail "rows: '$(rows)'"
$TMUX send-keys -t s:0.0 Down Enter || exit 1
wait_until closed || fail "mode not closed"
v=$($TMUX show-options -v @picked)
# set -F expands the text that replaced %%; switch_item stays as it is.
[ "$v" = 'beta s:beta #{session_name}' ] || fail "picked: '$v'"

# -r and -F.
$TMUX switch-mode -t s:0.0 -r -f "$DIR/list" -F '<#{switch_item}>' || exit 1
wait_until rows_are '<gamma>|<beta #{session_name}>|<alpha>|' ||
	fail "rows with -r: '$(rows)'"
$TMUX send-keys -t s:0.0 Escape || exit 1
wait_until closed || fail "mode not closed"

# A row with no text is left out.
$TMUX switch-mode -t s:0.0 -f "$DIR/list" \
    -F '#{?#{==:#{switch_item},alpha},,#{switch_item}}' || exit 1
wait_until rows_are 'beta #{session_name}|gamma||' ||
	fail "rows with an empty one: '$(rows)'"
$TMUX send-keys -t s:0.0 Escape || exit 1
wait_until closed || fail "mode not closed"

v=$($TMUX switch-mode -t s:0.0 -f "$DIR/none" 2>&1) && fail "no file accepted"
[ "$v" = "No such file or directory: $DIR/none" ] || fail "no file: $v"
v=$($TMUX switch-mode -t s:0.0 -f "$DIR/binary" 2>&1) && fail "binary accepted"
[ "$v" = "$DIR/binary: contains binary data" ] || fail "binary: $v"
closed || fail "in a mode after an error"

cleanup
exit 0
