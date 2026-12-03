#!/bin/sh

# prompt-command-cursor-colour is the colour of the cursor in the command prompt
# when status-keys is vi and the prompt is in command mode (tmux 73fd01c986);
# prompt-cursor-colour is the colour in insert mode. A theme colour is mapped to
# the colour of the theme of the client before it is sent to the terminal.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# colour WANT TEXT: the cursor colour that the outer server has is WANT.
colour() {
	out=$($TMUX2 display -p '#{cursor_colour}')
	[ "$out" = "$1" ] || fail "$2: cursor colour '$out', want '$1'"
}

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status-keys vi || exit 1
$TMUX set -g prompt-cursor-colour '#ff0000' || exit 1
# The old spelling is the same option.
$TMUX set -g prompt-command-cursor-color '#0000ff' || fail "prompt-command-cursor-color"
[ "$($TMUX show -gv prompt-command-cursor-colour)" = '#0000ff' ] || fail "option not set"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX2 send-keys C-b :
sleep 1
colour '#ff0000' "insert mode"
$TMUX2 send-keys Escape
sleep 1
colour '#0000ff' "command mode"
$TMUX2 send-keys i
sleep 1
colour '#ff0000' "insert mode again"
$TMUX2 send-keys Enter
sleep 1

# A theme colour: the terminal gets the colour of the theme, not a number made
# from the theme colour bits.
$TMUX set -s dark-theme-red '#aa0000' || exit 1
$TMUX set -s theme dark || exit 1
$TMUX set -g prompt-cursor-colour themered || exit 1
$TMUX2 send-keys C-b :
sleep 1
colour '#aa0000' "theme colour"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
