#!/bin/sh

# The style that select-pane -P sets keeps its bytes, also when they are not
# valid UTF-8: select-pane -g and show-options -v give them as they are (the
# client is UTF-8 capable, so the bytes go out as they are), as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# same WHAT WANT GOT: the bytes of the two texts are the same.
same()
{
	w=$(printf '%s\n' "$2" | od -An -c)
	g=$(printf '%s\n' "$3" | od -An -c)
	[ "$g" = "$w" ] || fail "$1: got '$g', want '$w'"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX splitw -d 'sleep 100' || exit 1

# A style with ASCII only.
$TMUX select-pane -t 0 -P 'fg=red' || fail "select-pane -P failed"
same "-g ascii" 'fg=red' "$($TMUX select-pane -t 0 -g)"

# A style with a byte that is not UTF-8.
BAD=$(printf 'fg=x\377y')
$TMUX select-pane -t 0 -P "$BAD" || fail "select-pane -P with a byte failed"
same "-g" "$BAD" "$($TMUX select-pane -t 0 -g)"
same "window-style" "$BAD" "$($TMUX show-options -pv -t 0 window-style)"
same "window-active-style" "$BAD" "$($TMUX show-options -pv -t 0 window-active-style)"
# The other pane has the style that it had.
same "other pane" 'default' "$($TMUX select-pane -t 1 -g)"

$TMUX kill-server 2>/dev/null
exit 0
