#!/bin/sh

# The colour options cursor-colour, prompt-cursor-colour, display-panes-colour,
# display-panes-active-colour and clock-mode-colour are strings that are
# expanded as formats, like styles. A value that is not a format must be a
# colour ("invalid colour: x"); an empty value is allowed.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y12 'sleep 100' || exit 1

# The cursor colours have an empty default.
[ -z "$($TMUX show -gv cursor-colour)" ] || fail "cursor-colour default"
[ -z "$($TMUX show -gv prompt-cursor-colour)" ] || fail "prompt-cursor-colour default"

# A value is a colour, a format or empty.
for o in cursor-colour prompt-cursor-colour display-panes-colour \
    display-panes-active-colour clock-mode-colour; do
	out=$($TMUX set -g $o foo 2>&1)
	[ "$out" = "invalid colour: foo" ] || fail "$o foo: '$out'"
	out=$($TMUX set -g $o 'red,bold' 2>&1)
	[ "$out" = "invalid colour: red,bold" ] || fail "$o red,bold: '$out'"
	$TMUX set -g $o '#ff0000' || fail "$o #ff0000"
	$TMUX set -g $o 'colour200' || fail "$o colour200"
	$TMUX set -g $o '#{?x,red,blue}' || fail "$o format"
	$TMUX set -g $o '' || fail "$o empty"
	[ -z "$($TMUX show -gv $o)" ] || fail "$o empty: '$($TMUX show -gv $o)'"
done

# The cursor colour is expanded when it is set on a pane.
$TMUX set -g cursor-colour '#{?#{==:1,1},red,blue}' || exit 1
$TMUX new-window -d 'sleep 100' || exit 1
out=$($TMUX display -p -t:1 '#{cursor_colour}')
[ "$out" = red ] || fail "cursor colour format: '$out'"
$TMUX set -g cursor-colour '#ff0000' || exit 1
out=$($TMUX display -p -t:1 '#{cursor_colour}')
[ "$out" = '#ff0000' ] || fail "cursor colour change: '$out'"
$TMUX set -g cursor-colour '' || exit 1
out=$($TMUX display -p -t:1 '#{cursor_colour}')
[ "$out" = none ] || fail "cursor colour empty: '$out'"

# The clock colour is expanded each time the clock is drawn. An outer server
# shows the colours that the client draws.
row() { $TMUX2 capture-pane -p -e -t0 | grep -c "$1"; }
$TMUX set -g status off
$TMUX set -gw clock-mode-colour '#{?#{==:#{pane_title},one},red,blue}' || exit 1
$TMUX select-pane -t:0 -T one || exit 1
$TMUX clock-mode -t:0 || exit 1
$TMUX2 new -d -x60 -y12 "env TERM=xterm-256color $TMUX attach -t:0" || exit 1
sleep 1
[ "$(row '41m')" -gt 0 ] || fail "red clock: $($TMUX2 capture-pane -p -e -t0)"
$TMUX select-pane -t:0 -T two || exit 1
sleep 2
[ "$(row '44m')" -gt 0 ] || fail "blue clock: $($TMUX2 capture-pane -p -e -t0)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
