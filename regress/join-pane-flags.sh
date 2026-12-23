#!/bin/sh
# Fails on tmux 3.8 on purpose: the space of a moved pane goes to the next pane there.

# join-pane: the source pane moves to the window of the target pane (also in
# another session), the window of the source is killed when it has no pane
# left, without -d the joined pane is the current one for the next command of
# the line, -b and -f choose the place and the size, and the marked pane is the
# source when -s is not given. The errors of the size flags and of move-pane
# keep their text.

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

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# panes TARGET: the panes of a window as id@left,top:widthxheight, in the order
# of the list.
panes()
{
	$TMUX list-panes -t "$1" -F '#{pane_id}@#{pane_left},#{pane_top}:#{pane_width}x#{pane_height}' | paste -sd' '
}

# windows SESSION: the windows as index=panes
windows()
{
	$TMUX list-windows -t "$1" -F '#I=#{window_panes}' | paste -sd' '
}

$TMUX new-session -d -x 80 -y 24 -s t sleep 100 || fail "new-session failed"
$TMUX new-window -d -t t:1 sleep 100 || fail "new-window failed"
$TMUX new-window -d -t t:2 sleep 100 || fail "new-window failed"
$TMUX new-session -d -x 80 -y 24 -s u sleep 100 || fail "new-session u failed"
check "$(windows t)" '0=1 1=1 2=1' "start"

# The source window has no pane left: it is killed. The pane goes below the target.
$TMUX join-pane -d -v -s t:1.0 -t t:0.0 || fail "join-pane failed"
check "$(windows t)" '0=2 2=1' "window of the source is gone"
check "$(panes t:0)" '%0@0,0:80x12 %1@0,13:80x11' "joined below"

# -b puts the pane before the target.
$TMUX join-pane -d -b -h -s t:2.0 -t t:0.1 || fail "join-pane -b failed"
check "$(windows t)" '0=3' "second window is gone"
check "$(panes t:0)" '%0@0,0:80x12 %2@0,13:40x11 %1@41,13:39x11' "joined before"

# -f uses the full size of the window.
$TMUX join-pane -d -f -h -s t:0.2 -t t:0.0 || fail "join-pane -f -h failed"
check "$(panes t:0)" '%0@0,0:40x12 %2@0,13:40x11 %1@41,0:39x24' "-f -h"
$TMUX join-pane -d -f -v -s t:0.1 -t t:0.0 || fail "join-pane -f -v failed"
check "$(panes t:0)" '%0@0,0:40x12 %1@41,0:39x12 %2@0,13:80x11' "-f -v"

# Another session.
$TMUX new-window -d -t t:3 sleep 100 || fail "new-window failed"
$TMUX join-pane -d -s t:3.0 -t u:0.0 || fail "join-pane to u failed"
check "$(windows t)" '0=3' "t after the move"
check "$(windows u)" '0=2' "u after the move"
check "$(panes u:0)" '%3@0,0:80x12 %4@0,13:80x11' "in u"

# Without -d the joined pane is the active one, and the next command has it.
$TMUX new-window -d -t t:4 sleep 100 || fail "new-window failed"
check "$($TMUX join-pane -s t:4.0 -t t:0.0 \; display-message -p '#{pane_id} #{window_index}')" '%5 0' "current after join-pane"
check "$($TMUX list-panes -t t:0 -F '#{pane_id}:#{pane_active}' | paste -sd' ')" '%0:0 %5:1 %1:0 %2:0' "active pane"
check "$(windows t)" '0=4' "t after the join"

# The marked pane is the source when there is no -s.
$TMUX new-window -d -t t:6 sleep 100 || fail "new-window failed"
$TMUX select-pane -m -t t:6.0 || fail "select-pane -m failed"
$TMUX join-pane -d -t t:0.0 || fail "join-pane of the marked pane failed"
check "$(windows t)" '0=5' "t after the marked pane"

# The sizes.
$TMUX split-window -d -t u:0 sleep 100 || fail "split failed"
$TMUX split-window -d -t u:0 sleep 100 || fail "split failed"
check "$(panes u:0)" '%3@0,0:80x3 %8@0,4:80x2 %7@0,7:80x5 %4@0,13:80x11' "u before the sizes"
$TMUX join-pane -d -l 5 -s u:0.2 -t u:0.0 || fail "join-pane -l failed"
check "$(panes u:0)" '%3@0,0:80x1 %7@0,2:80x1 %8@0,4:80x8 %4@0,13:80x11' "-l 5"
$TMUX join-pane -d -h -l 25% -s u:0.2 -t u:0.0 || fail "join-pane -l 25% failed"
check "$(panes u:0)" '%3@0,0:59x1 %8@60,0:20x1 %7@0,2:80x10 %4@0,13:80x11' "-h -l 25%"
check "$(err join-pane -d -l 9999 -s u:0.2 -t u:0.0)" "size or position no space for a new pane" "-l 9999"
check "$(err join-pane -d -l abc -s u:0.2 -t u:0.0)" "size or position invalid tiled geometry invalid" "-l abc"
check "$(err join-pane -d -p 101 -s u:0.2 -t u:0.0)" "size or position invalid tiled geometry too large" "-p 101"

# The errors.
check "$(err join-pane -s t:0.0 -t t:0.0)" "source and target panes must be different" "same pane"
$TMUX new-pane -d -t t:0 sleep 100 || fail "new-pane failed"
float=$($TMUX list-panes -t t:0 -F '#{pane_id} #{pane_floating_flag}' | grep ' 1$' | cut -d' ' -f1)
check "$(err move-pane -t t:0.0 -P front)" "pane is not floating" "move-pane of a tiled pane"
check "$(err move-pane -t "$float" -P bogus)" "unknown position: bogus" "-P bogus"
check "$(err move-pane -t "$float" -z abc)" "z-index invalid" "-z abc"
check "$(err move-pane -t "$float" -U abc)" "offset invalid" "-U abc"
check "$(err move-pane -t "$float" -D 99999999999)" "offset too large" "-D too large"
check "$(err move-pane -t "$float" -X abc)" "position invalid" "-X abc"
check "$(err move-pane -t "$float" -Y 1000000)" "position too large" "-Y too large"

exit 0
