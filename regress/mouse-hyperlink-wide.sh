#!/bin/sh

# The mouse_hyperlink format of a click on the second cell of a wide character
# is the hyperlink of the character.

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

# The line is "ab", a link on a wide character (columns 3 and 4), "cd".
LC_ALL=C.UTF-8 $TMUX new -d -x40 -y10 "printf 'ab\\033]8;;http://wide.example\\033\\\\\\344\\270\\255\\033]8;;\\033\\\\cd\\n'; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX bind -n MouseDown1Pane set -gF @hit '#{mouse_hyperlink}' || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

click 3 1
[ "$($TMUX show -gv @hit)" = "http://wide.example" ] || fail "first cell: $($TMUX show -gv @hit)"
$TMUX set -g @hit none
click 4 1
[ "$($TMUX show -gv @hit)" = "http://wide.example" ] || fail "second cell: $($TMUX show -gv @hit)"
click 5 1
[ "$($TMUX show -gv @hit)" = "" ] || fail "after: $($TMUX show -gv @hit)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
