#!/bin/sh

# tmux dac6514147 "Report the terminal's own theme to panes rather than
# guessing from the background": a pane that asks for the theme (CSI ? 996 n)
# gets the theme that an attached client reported, also when the background
# colour of the pane says the opposite. The terminal here is an outer server,
# which knows the theme from window-style; the pane has the other background.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# Run a pane that asks for the theme and keeps the 9 bytes of the reply in $OUT as hex.
ask() {
	: >"$OUT"
	$TMUX2 new-window -d "stty raw -echo; printf '\033[?996n'; dd bs=1 count=9 2>/dev/null | od -An -tx1 >$OUT" || exit 1
	sleep 1
	tr -d '\n' <"$OUT" | sed 's/^ //'
}

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g window-style bg=black || exit 1
$TMUX2 new -d -x40 -y10 'sleep 100' || exit 1
$TMUX2 set -g window-style bg=white || exit 1
$TMUX neww -d "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
sleep 1
$TMUX select-window -t:1
sleep 1
[ "$($TMUX2 list-clients -F '#{client_theme}')" = dark ] || fail "the client has no dark theme"

# The client is dark (reply 1), the pane background is light (reply 2).
[ "$(ask)" = "1b 5b 3f 39 39 37 3b 31 6e" ] || fail "dark client, light pane: '$(ask)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
