#!/bin/sh

# The styles and the message that split-window gives to the new pane with -s,
# -S, -R and -m keep their bytes, also when they are not valid UTF-8: the
# options of the new pane have them as they are (show-options -v gives them
# with the bytes, as the client is UTF-8 capable), as tmux 3.8 does.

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

# ASCII only.
$TMUX splitw -d -s 'fg=red' -S 'bg=blue' -R 'fg=green' -m 'done' 'sleep 100' ||
	fail "split-window with ASCII failed"
same "ascii -s" 'fg=red' "$($TMUX show-options -pv -t 0.1 window-style)"
same "ascii -S" 'bg=blue' "$($TMUX show-options -pv -t 0.1 pane-active-border-style)"
same "ascii -R" 'fg=green' "$($TMUX show-options -pv -t 0.1 pane-border-style)"
same "ascii -m" 'done' "$($TMUX show-options -pv -t 0.1 remain-on-exit-format)"

# A byte that is not UTF-8 in each value.
S=$(printf 'fg=x\377y')
A=$(printf 'bg=x\377y')
R=$(printf 'fg=x\377y,bg=x\377y')
M=$(printf 'm\377m')
$TMUX splitw -d -s "$S" -S "$A" -R "$R" -m "$M" 'sleep 100' ||
	fail "split-window with bytes failed"
# The new pane is next to the active pane 0, so it is pane 1.
same "-s" "$S" "$($TMUX show-options -pv -t 0.1 window-style)"
same "-s active" "$S" "$($TMUX show-options -pv -t 0.1 window-active-style)"
same "-S" "$A" "$($TMUX show-options -pv -t 0.1 pane-active-border-style)"
same "-R" "$R" "$($TMUX show-options -pv -t 0.1 pane-border-style)"
same "-m" "$M" "$($TMUX show-options -pv -t 0.1 remain-on-exit-format)"

$TMUX kill-server 2>/dev/null
exit 0
