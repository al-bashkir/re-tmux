#!/bin/sh

# The formats cursor_colour, cursor_shape, cursor_blinking and
# cursor_very_visible give the cursor style that the pane has set.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fmt='#{cursor_colour} #{cursor_shape} #{cursor_blinking} #{cursor_very_visible}'

$TMUX new -d -x40 -y10 cat || exit 1
sleep 1
got=$($TMUX display -p "$fmt")
[ "$got" = "none default 0 0" ] || { echo "default: '$got'"; exit 1; }

# Blinking underline, in red (shown as its RGB value).
$TMUX respawn-pane -k "printf '\\033[3 q\\033]12;red\\007'; cat" || exit 1
sleep 1
got=$($TMUX display -p "$fmt")
[ "$got" = "#ff0000 underline 1 0" ] || { echo "underline: '$got'"; exit 1; }

# Steady bar, in a colour with a value.
$TMUX respawn-pane -k "printf '\\033[6 q\\033]12;#112233\\007'; cat" || exit 1
sleep 1
got=$($TMUX display -p "$fmt")
[ "$got" = "#112233 bar 0 0" ] || { echo "bar: '$got'"; exit 1; }

$TMUX respawn-pane -k "printf '\\033[2 q'; cat" || exit 1
sleep 1
got=$($TMUX display -p '#{cursor_shape} #{cursor_blinking}')
[ "$got" = "block 0" ] || { echo "block: '$got'"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
