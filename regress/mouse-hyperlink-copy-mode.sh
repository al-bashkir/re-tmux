#!/bin/sh

# In copy mode, the mouse_hyperlink format is the hyperlink at the position in
# the copy mode screen (scrolled into the history), not in the pane screen.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send a click, as SGR sequences, to the client that runs in the outer server.
click() { $TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"; sleep 1; }

$TMUX new -d -x40 -y10 "printf '\\033]8;;http://example.com\\033\\\\LINK\\033]8;;\\033\\\\\\n'; seq 1 30; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
# In copy mode, the click is bound in the copy mode tables.
for t in root copy-mode copy-mode-vi; do
	$TMUX bind -T $t MouseDown1Pane set -gF @hit '#{mouse_hyperlink}' || exit 1
done
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Not in a mode, the link is in the history, out of the screen.
click 2 1
[ "$($TMUX show -gv @hit)" = "" ] || fail "not in a mode: $($TMUX show -gv @hit)"

$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top || exit 1
sleep 1
click 2 1
[ "$($TMUX show -gv @hit)" = "http://example.com" ] || fail "copy mode: $($TMUX show -gv @hit)"
click 20 1
[ "$($TMUX show -gv @hit)" = "" ] || fail "no link: $($TMUX show -gv @hit)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
