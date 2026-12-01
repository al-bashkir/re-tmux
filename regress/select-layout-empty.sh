#!/bin/sh

# A layout string with no cell in it (the checksum of an empty body, or a body
# that does not start with a size) is refused as "invalid layout" (tmux
# 97472e374f: layout_construct returns at once when it cannot make a cell).
# It was read as a window with no panes and gave "have 2 panes but need 0".

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
before=$($TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}')

# 0000 is the checksum of the empty body; 2c is the checksum of "," ("," is 44).
for layout in '0000,' '002c,,'; do
	err=$($TMUX select-layout "$layout" 2>&1) && fail "'$layout' accepted"
	case "$err" in
	"invalid layout"*) ;;
	*) fail "'$layout': '$err'" ;;
	esac
done
[ "$($TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}')" = "$before" ] || fail "the layout changed"

$TMUX kill-server 2>/dev/null
exit 0
