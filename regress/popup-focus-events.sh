#!/bin/sh

# Fails on tmux 3.8 on purpose: display-popup is a pane after tmux 3.8, and the pane under it gets no focus events.
#
# A pane that asked for focus events gets focus in when the client gets the
# focus, and no focus event when a popup opens over it or closes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

$TMUX -f/dev/null new -d -x80 -y24 "printf '\033[?1004h'; stty raw -echo; cat >$OUT" || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
# Focus in for the client (ESC [ I from the outer terminal).
$TMUX2 send-keys -H 1b 5b 49
sleep 1
# display-popup waits for the popup to close, so run it in the background.
$TMUX display-popup -c "$($TMUX list-clients -F '#{client_name}')" -E "sleep 2" &
wait
sleep 1

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
# Only the focus in at the start.
[ "$(od -An -c "$OUT" | tr -d ' \n')" = '033[I' ] || { od -c "$OUT"; exit 1; }
exit 0
