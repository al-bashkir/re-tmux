#!/bin/sh

. ./regress-common.inc

# resize-window with -U, -D, -L and -R and an adjustment (default 1), with -x
# and -y together with them, and the errors for an adjustment, a width and a
# height that are not good. A -L or -U that is larger than the size changes
# nothing. A window that was resized is manual. With no client -A and -a give
# the size from default-size.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
stop_server $TMUX

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
size() { $TMUX display-message -p -t "${1:-:}" '#{window_width}x#{window_height}'; }
# step WANT-ERROR WANT-SIZE COMMAND...
step() {
	werr=$1; wsize=$2; shift 2
	e=$($TMUX "$@" 2>&1)
	[ "$e" = "$werr" ] || fail "$*: error '$e' (wanted '$werr')"
	[ "$(size)" = "$wsize" ] || fail "$*: size $(size) (wanted $wsize)"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
[ "$($TMUX show -gwv window-size)" = latest ] || fail "default window-size is not latest"

step '' 85x24 resize-window -R 5
[ "$($TMUX show -wv window-size)" = manual ] || fail "window-size is not manual: $($TMUX show -wv window-size)"
step '' 86x24 resize-window -R
step '' 86x30 resize-window -D 6
step '' 86x29 resize-window -U
step '' 76x29 resize-window -L 10
step '' 76x19 resize-window -U 10
# A step that is larger than the size changes nothing.
step '' 76x19 resize-window -L 77
step '' 76x19 resize-window -U 20
step '' 1x19 resize-window -L 75
# -x and -y set the size first, then the step is applied.
step '' 50x20 resize-window -x 50 -y 20
step '' 53x20 resize-window -x 50 -R 3
step '' 53x22 resize-window -y 20 -D 2
step '' 40x22 resize-window -x 41 -L
# Only one of the flags of the step counts: the first in the order L R U D.
step '' 39x22 resize-window -L -R
step '' 39x21 resize-window -U -D

# The pane that is not floating follows the window.
[ "$($TMUX list-panes -F '#{pane_width}' | tr '\n' ' ')" = '39 39 ' ] || fail "panes: $($TMUX list-panes -F '#{pane_width}' | tr '\n' ' ')"

# The errors.
step 'adjustment too small' 39x21 resize-window -R 0
step 'adjustment invalid' 39x21 resize-window -R x
step 'adjustment too large' 39x21 resize-window -R 2147483648
step 'adjustment invalid' 39x21 resize-window -R ''
step 'width too small' 39x21 resize-window -x 0
step 'width too large' 39x21 resize-window -x 10001
step 'width invalid' 39x21 resize-window -x w
step 'height too small' 39x21 resize-window -y 0
step 'height too large' 39x21 resize-window -y 10001
step 'height invalid' 39x21 resize-window -y h
# The width is checked before the height.
step 'width too small' 39x21 resize-window -x 0 -y 0
step '' 10000x10000 resize-window -x 10000 -y 10000

# With no client, the largest and the smallest client size is default-size.
$TMUX set default-size 70x30 || fail "default-size"
step '' 70x30 resize-window -A
step '' 70x30 resize-window -x 20 -y 10 -a
step '' 20x10 resize-window -x 20 -y 10
step '' 70x30 resize-window -x 20 -y 10 -A -R 4

$TMUX kill-server 2>/dev/null
exit 0
