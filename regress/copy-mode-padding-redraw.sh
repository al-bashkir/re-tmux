#!/bin/sh
# Fails on tmux 3.8 on purpose: a padding cell has no width when lines reflow.

# Copy mode draws the padding cell of a wide character as a space when the
# character before it was not drawn (after a resize the padding cell can
# start a line), and a tab as spaces (a rectangle selection can start or end
# inside a tab). The outer client shows the screen of copy mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

start() {
	stop_server $TMUX2
	stop_server $TMUX
	$TMUX new -d -x40 -y8 -s s "$1; cat" || exit 1
	$TMUX set -s escape-time 0 || exit 1
	$TMUX set -g mode-style bg=red,fg=white || exit 1
	$TMUX2 new -d -x40 -y9 "env TERM=xterm-256color $TMUX attach -t s:0" || exit 1
	sleep 1
}

# A wide character and its padding cell take two columns in a reflow, so the x
# starts the next line with no padding cell before it.
start 'printf "12345678901234567890123456789012345678\344\275\240x\n"'
$TMUX copy-mode -t s:0 || fail "copy-mode failed"
$TMUX resize-window -t s:0 -x 20 || fail "resize-window failed"
$TMUX2 resize-window -t 0 -x 20
sleep 1
screen=$($TMUX2 capture-pane -p -t 0)
echo "$screen" | grep -q '^x$' ||
	fail "the x does not start the line: $screen"

# A rectangle selection from column 1 to column 3 of the tab line: the tab
# is drawn as spaces, so only the columns of the rectangle are selected.
start 'printf "a\tb\n\tx\n"'
$TMUX copy-mode -t s:0 || fail "copy-mode failed"
$TMUX send-keys -t s:0 -X top-line || exit 1
$TMUX send-keys -t s:0 -X start-of-line || exit 1
$TMUX send-keys -t s:0 -X cursor-right || exit 1
$TMUX send-keys -t s:0 -X begin-selection || exit 1
$TMUX send-keys -t s:0 -X rectangle-toggle || exit 1
$TMUX send-keys -t s:0 -X cursor-right || exit 1
$TMUX send-keys -t s:0 -X cursor-right || exit 1
$TMUX send-keys -t s:0 -X cursor-down || exit 1
sleep 0.5
row=$($TMUX2 capture-pane -p -e -t 0 | sed -n 2p)
want=$(printf '\033[39m\033[49m \033[37m\033[41m       x')
[ "$row" = "$want" ] || fail "second line with the rectangle: got $(echo "$row" | cat -v)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
