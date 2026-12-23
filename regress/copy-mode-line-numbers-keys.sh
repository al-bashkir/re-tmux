#!/bin/sh
# Fails on tmux 3.8 on purpose: the pane menu of tmux 3.8 has other item names.

# The commands line-numbers-on, line-numbers-off and line-numbers-toggle show
# and hide the line numbers of copy mode even when copy-mode-line-numbers is
# off; the format copy_line_numbers tells if they are shown. The key L (emacs)
# and the pane menu use them, and the menu also has an item for the refresh
# (format refresh_active).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# What does the format give for the pane in copy mode?
fmt() { $TMUX display -p "$1"; }

$TMUX new -d -x30 -y8 "seq 1 30; cat" || exit 1
$TMUX set -g status off || exit 1
sleep 1

[ "$($TMUX list-keys -T copy-mode -F '#{key_command}' L)" = \
    "send-keys -X line-numbers-toggle" ] || fail "key L of copy-mode"

menu=$($TMUX list-keys -T root -F '#{key_command}' MouseDown3Pane) ||
	fail "list-keys MouseDown3Pane"
for text in "Line Numbers Off" "Line Numbers On" "send-keys -X line-numbers-toggle" \
    "Refresh Off" "Refresh On" "send-keys -X refresh-toggle"; do
	case "$menu" in
	*"$text"*) ;;
	*) fail "menu has no: $text" ;;
	esac
done
case "$menu" in
*"{send -X open-output}"*|*"send-keys -X open-output"*) fail "menu has Edit" ;;
esac

# The option is off: the numbers are not shown until a command asks for them.
[ "$($TMUX show -gwv copy-mode-line-numbers)" = off ] || fail "default is not off"
$TMUX copy-mode || exit 1
[ "$(fmt '#{copy_line_numbers}')" = 0 ] || fail "numbers shown at the start"

$TMUX send -X line-numbers-on || fail "line-numbers-on"
[ "$(fmt '#{copy_line_numbers}')" = 1 ] || fail "line-numbers-on: not shown"
$TMUX send -X line-numbers-on || fail "line-numbers-on again"
[ "$(fmt '#{copy_line_numbers}')" = 1 ] || fail "line-numbers-on again: not shown"

$TMUX send -X line-numbers-off || fail "line-numbers-off"
[ "$(fmt '#{copy_line_numbers}')" = 0 ] || fail "line-numbers-off: still shown"
$TMUX send -X line-numbers-off || fail "line-numbers-off again"
[ "$(fmt '#{copy_line_numbers}')" = 0 ] || fail "line-numbers-off again: shown"

$TMUX send -X line-numbers-toggle || fail "toggle on"
[ "$(fmt '#{copy_line_numbers}')" = 1 ] || fail "toggle: not shown"
$TMUX send -X line-numbers-toggle || fail "toggle off"
[ "$(fmt '#{copy_line_numbers}')" = 0 ] || fail "toggle: still shown"
$TMUX send -X cancel

# With the option on, the numbers are shown, and off hides them for this mode.
$TMUX set -w copy-mode-line-numbers absolute || exit 1
$TMUX copy-mode || exit 1
[ "$(fmt '#{copy_line_numbers}')" = 1 ] || fail "absolute: not shown"
$TMUX send -X line-numbers-off || fail "absolute: line-numbers-off"
[ "$(fmt '#{copy_line_numbers}')" = 0 ] || fail "absolute: still shown"
$TMUX send -X line-numbers-on || fail "absolute: line-numbers-on"
[ "$(fmt '#{copy_line_numbers}')" = 1 ] || fail "absolute: on, not shown"
$TMUX send -X cancel

# The refresh is not active in a new copy mode; refresh-toggle changes it.
$TMUX copy-mode || exit 1
[ "$(fmt '#{refresh_active}')" = 0 ] || fail "refresh active at the start"
$TMUX send -X refresh-toggle || fail "refresh-toggle on"
[ "$(fmt '#{refresh_active}')" = 1 ] || fail "refresh not active"
$TMUX send -X refresh-toggle || fail "refresh-toggle off"
[ "$(fmt '#{refresh_active}')" = 0 ] || fail "refresh still active"
$TMUX send -X cancel

$TMUX kill-server 2>/dev/null
exit 0
