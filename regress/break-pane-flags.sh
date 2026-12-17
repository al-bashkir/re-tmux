#!/bin/sh

# break-pane: a pane of a window with more panes goes to a new window, and a
# window with one pane moves (to the index of -t, and to another session);
# -a and -b put the new window after or before the target; -n names it and
# turns automatic-rename off; -P -F prints the new pane; without -d the new
# window is the current one for the next command of the line. The errors:
# "index in use", "same index", "sessions are grouped" and "pane is modal".

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# check GOT WANT WHAT
check()
{
	[ "$1" = "$2" ] || fail "$3: got '$1', want '$2'"
}

# windows SESSION: the windows as index=name:panes
windows()
{
	$TMUX list-windows -t "$1" -F '#I=#W:#{window_panes}' | paste -sd' '
}

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

$TMUX new-session -d -x 80 -y 24 -s t -n w0 sleep 100 || fail "new-session failed"
$TMUX set -g automatic-rename off || fail "set failed"
$TMUX split-window -d -t t:0 sleep 100 || fail "split failed"
$TMUX split-window -d -t t:0 sleep 100 || fail "split failed"
$TMUX split-window -d -t t:0 sleep 100 || fail "split failed"
$TMUX new-window -d -t t:3 -n w3 sleep 100 || fail "new-window failed"
$TMUX new-session -d -x 80 -y 24 -s u -n u0 sleep 100 || fail "new-session u failed"
check "$(windows t)" '0=w0:4 3=w3:1' "start"

# A pane of a window with more panes goes to the first free index (the window
# keeps its name by the default name of the command, here sleep).
$TMUX break-pane -d -s t:0.3 -t t: || fail "break-pane failed"
check "$(windows t)" '0=w0:3 1=sleep:1 3=w3:1' "break-pane -d"

# -n names the window, and turns automatic-rename off for it.
$TMUX break-pane -d -n named -s t:0.2 -t t: || fail "break-pane -n failed"
check "$(windows t)" '0=w0:2 1=sleep:1 2=named:1 3=w3:1' "break-pane -n"
check "$($TMUX show-options -wv -t t:2 automatic-rename)" off "automatic-rename of -n"

# -a puts the window after the target (the later windows move up), -b before it.
$TMUX break-pane -d -a -n after -s t:0.1 -t t:1 || fail "break-pane -a failed"
check "$(windows t)" '0=w0:1 1=sleep:1 2=after:1 3=named:1 4=w3:1' "break-pane -a"
$TMUX split-window -d -t t:0 sleep 100 || fail "split failed"
$TMUX break-pane -d -b -n before -s t:0.1 -t t:1 || fail "break-pane -b failed"
check "$(windows t)" '0=w0:1 1=before:1 2=sleep:1 3=after:1 4=named:1 5=w3:1' "break-pane -b"

# The index of -t: it must be free.
$TMUX split-window -d -t t:0 sleep 100 || fail "split failed"
want="index in use: 1"
check "$(err break-pane -d -s t:0.1 -t t:1)" "$want" "index in use"
$TMUX break-pane -d -n at9 -s t:0.1 -t t:9 || fail "break-pane -t 9 failed"
check "$(windows t)" '0=w0:1 1=before:1 2=sleep:1 3=after:1 4=named:1 5=w3:1 9=at9:1' "break-pane -t 9"

# A window with one pane moves, and keeps its pane. -n names it.
$TMUX break-pane -d -s t:4.0 -t t:7 || fail "break-pane of a one pane window failed"
check "$(windows t)" '0=w0:1 1=before:1 2=sleep:1 3=after:1 5=w3:1 7=named:1 9=at9:1' "move to 7"
$TMUX break-pane -d -n renamed -s t:7.0 -t t:8 || fail "break-pane -n of a one pane window failed"
check "$(windows t)" '0=w0:1 1=before:1 2=sleep:1 3=after:1 5=w3:1 8=renamed:1 9=at9:1' "move to 8 with a name"
check "$($TMUX show-options -wv -t t:8 automatic-rename)" off "automatic-rename of a moved window"
check "$(err break-pane -d -s t:8.0 -t t:8)" "same index: 8" "same index"
check "$(err break-pane -d -s t:8.0 -t t:9)" "index in use: 9" "index in use by a one pane window"

# Another session.
$TMUX break-pane -d -s t:8.0 -t u:5 || fail "break-pane to u failed"
check "$(windows u)" '0=u0:1 5=renamed:1' "to another session"
check "$(windows t)" '0=w0:1 1=before:1 2=sleep:1 3=after:1 5=w3:1 9=at9:1' "from t"
$TMUX split-window -d -t t:3 sleep 100 || fail "split failed"
$TMUX break-pane -d -s t:3.1 -t u: || fail "break-pane of a pane to u failed"
check "$(windows u)" '0=u0:1 1=sleep:1 5=renamed:1' "pane to another session"

# Sessions of one group.
$TMUX new-session -d -t t -s g || fail "new-session -t failed"
check "$(err break-pane -d -s t:9.0 -t g:20)" "sessions are grouped" "grouped"

# -P prints the new pane, with -F or the default format.
$TMUX split-window -d -t t:5 sleep 100 || fail "split failed"
check "$($TMUX break-pane -d -P -s t:5.1 -t t:6)" "t:6.0" "-P"
check "$($TMUX split-window -d -t t:6 sleep 100 \; break-pane -d -P -F '#{window_index}/#{pane_index}/#{window_name}' -s t:6.1 -t t:11)" "11/0/sleep" "-P -F"

# Without -d the new window is current, and the next command of the line has it.
$TMUX split-window -d -t t:5 sleep 100 || fail "split failed"
check "$($TMUX break-pane -s t:5.1 -t t:12 \; display-message -p '#{window_index}.#{pane_index}')" "12.0" "current after break-pane"
check "$($TMUX display-message -p -t t: '#{window_index}')" 12 "current window"

# A zoomed window is unzoomed.
$TMUX split-window -d -t t:5 sleep 100 || fail "split failed"
$TMUX resize-pane -Z -t t:5.0 || fail "zoom failed"
check "$($TMUX display-message -p -t t:5 '#{window_zoomed_flag}')" 1 "zoomed"
$TMUX break-pane -d -s t:5.1 -t t:13 || fail "break-pane of a zoomed window failed"
check "$($TMUX display-message -p -t t:5 '#{window_zoomed_flag}')" 0 "unzoomed"

# A modal pane stays.
$TMUX new-pane -d -O -t t:5 sleep 100 || fail "new-pane -O failed"
modal=$($TMUX list-panes -t t:5 -F '#{pane_id} #{pane_floating_flag}' | tail -n 1 | cut -d' ' -f1)
check "$(err break-pane -s "$modal")" "pane is modal" "modal"

exit 0
