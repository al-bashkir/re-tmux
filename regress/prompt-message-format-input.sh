#!/bin/sh

# The prompt formats are built again each time the prompt is drawn from the
# saved target. The input is drawn after the text of message-format, so it
# starts after the decoration that message-format adds to the prompt. When the
# target of the prompt is gone the prompt still works.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The prompt line is the last line of the outer screen.
line() { $TMUX2 capture-pane -p | tail -1; }

$TMUX new -d -x40 -y5 cat || exit 1
$TMUX splitw -d cat || exit 1
$TMUX2 new -d -x40 -y5 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX set -g message-format '[#{message}]' || exit 1
$TMUX command-prompt -b -p 'x:' || exit 1
sleep 0.5
$TMUX2 send-keys a b
sleep 0.5
# tmux 3.8 draws a space before the closing bracket, so test only the bracket.
case "$(line)" in
"[x:"*"]ab"*) ;;
*) fail "message-format: $(line)" ;;
esac
$TMUX2 send-keys Escape
sleep 0.5

# Kill the target pane while the prompt is open: the format is built again for
# the next redraw and must not use the freed pane.
$TMUX set -gu message-format || exit 1
$TMUX selectp -t %1 || exit 1
$TMUX command-prompt -b -p 'p=#{pane_id}:' || exit 1
sleep 0.5
[ "$(line)" = "p=%1:" ] || fail "target: $(line)"
$TMUX kill-pane -t %1 || exit 1
$TMUX2 send-keys c
sleep 0.5
case "$(line)" in
"p=%1:"*) fail "killed pane id: $(line)" ;;
"p="*c) ;;
*) fail "killed: $(line)" ;;
esac
$TMUX2 send-keys Escape
sleep 0.5
$TMUX has || fail "server gone"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
