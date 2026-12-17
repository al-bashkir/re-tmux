#!/bin/sh

. ./regress-common.inc

# select-layout with no argument, with -o, with -E, with a layout that is not
# good, and in a zoomed window; next-layout and previous-layout with one pane.
# The checks compare the layout string of the window with one that the script
# took before. The window-layout-changed hook runs once after a command that
# selects a layout (also when the layout is the same), and not after a command
# that selects none or fails.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
stop_server $TMUX

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
lay() { $TMUX display-message -p -t "${1:-:}" '#{window_layout}'; }
hooks() { $TMUX show -gv @n; }
# same WANT WHAT: the layout of the window is the string WANT.
same() { [ "$(lay)" = "$1" ] || fail "$2: layout $(lay) (wanted $1)"; }
# differs WANT WHAT: the layout of the window is not the string WANT.
differs() { [ "$(lay)" != "$1" ] || fail "$2: the layout did not change"; }
# step WANT-ERROR HOOK COMMAND...: run a command, check its error text and
# that the hook ran (HOOK is 1) or did not run (HOOK is 0).
step() {
	werr=$1; whook=$2; shift 2
	before=$(hooks)
	e=$($TMUX "$@" 2>&1)
	[ "$e" = "$werr" ] || fail "$*: error '$e' (wanted '$werr')"
	ran=$(($(hooks) - before))
	[ "$ran" -gt 0 ] && ran=1
	[ "$ran" = "$whook" ] || fail "$*: the hook ran $ran (wanted $whook)"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX set -g @n 0 || exit 1
$TMUX set-hook -g window-layout-changed 'set -gF @n "#{e|+:#{@n},1}"' || exit 1
l0=$(lay)

# No argument and no layout that was selected before: nothing happens.
step '' 0 select-layout
same "$l0" "select-layout with no last layout"
# Each select-layout saves the layout that the window has: -o gives it back
# (here the same layout, so it changes nothing but fires the hook).
step '' 1 select-layout -o
same "$l0" "select-layout -o with the saved layout"

# A layout by name; with no argument the last layout comes again, also after
# the panes were resized.
step '' 1 select-layout tiled
tiled=$(lay)
differs "$l0" "select-layout tiled"
step '' 1 select-layout even-horizontal
even=$(lay)
differs "$tiled" "select-layout even-horizontal"
$TMUX resize-pane -t :.0 -x 10 || fail "resize-pane"
differs "$even" "resize-pane"
step '' 1 select-layout
same "$even" "select-layout with no argument"

# -o goes back to the layout before the last select-layout.
step '' 1 select-layout tiled
step '' 1 select-layout -o
same "$even" "select-layout -o"

# A name that is not a layout fails, the layout does not change, and the old
# layout is not lost.
step '' 1 select-layout tiled
step 'malformed layout header: nonsense' 0 select-layout nonsense
same "$tiled" "select-layout nonsense"
step '' 1 select-layout -o
same "$even" "select-layout -o after an error"

# A layout string: the one that was dumped comes back.
step '' 1 select-layout even-vertical
vert=$(lay)
step '' 1 select-layout "$tiled"
same "$tiled" "select-layout with a layout string"
step '' 1 select-layout "$vert"
same "$vert" "select-layout with the dumped layout"

# -E spreads the panes of the cell of the active pane (here the first row gets
# the width to the left pane: 40 and 39 in place of 39 and 40).
step '' 1 select-layout tiled
step '' 1 select-layout -E
differs "$tiled" "select-layout -E in tiled layout"
case "$(lay)" in
*'"w":40,"h":11,"x":0,"y":0,"a":true'*) ;;
*) fail "select-layout -E: the active pane is not 40 wide: $(lay)" ;;
esac

# A zoomed window is unzoomed.
$TMUX resize-pane -Z -t :.1 || fail "zoom"
[ "$($TMUX display-message -p '#{window_zoomed_flag}')" = 1 ] || fail "not zoomed"
step '' 1 select-layout even-horizontal
[ "$($TMUX display-message -p '#{window_zoomed_flag}')" = 0 ] || fail "select-layout left the window zoomed"

# One pane: next-layout and previous-layout run.
$TMUX new-window -d -n one 'sleep 100' || exit 1
step '' 1 next-layout -t :one
step '' 1 previous-layout -t :one

$TMUX kill-server 2>/dev/null
exit 0
