#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 tiles a floating pane that moves to its own window.

. ./regress-common.inc

# break-pane -W lifts a tiled pane out of the layout and makes it floating
# (tmux d0bf3bf06d). -x -y -X -Y give the size and the position as for new-pane
# (the size includes the border; the default is half the window width and a
# quarter of the height, cascaded from the top left). The tiled panes get the
# space of the pane, the pane is in front and active (unless -d is given), and
# window-layout-changed runs. A floating pane and a zoomed window are refused.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 1

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# info PANE: width, height, left, top, floating flag, active flag and Z index.
info() {
	$TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}+#{pane_left}+#{pane_top} f#{pane_floating_flag} a#{pane_active} z#{pane_z}' |
		grep "^$1 " | cut -d' ' -f2-
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX splitw -h 'sleep 100' || fail "splitw"
$TMUX splitw -v 'sleep 100' || fail "splitw 2"
$TMUX set-hook -g window-layout-changed 'set -g @hook yes' || exit 1

[ "$(info %2)" = "39x11+41+13 f0 a1 z1" ] || fail "before: '$(info %2)'"

# The pane gets the size and the position, is in front and active.
$TMUX break-pane -W -s %2 -x 30 -y 10 -X 5 -Y 3 || fail "break-pane -W"
[ "$(info %2)" = "28x8+6+4 f1 a1 z0" ] || fail "float: '$(info %2)'"
# The pane above takes the space.
[ "$(info %1)" = "39x24+41+0 f0 a0 z2" ] || fail "neighbour: '$(info %1)'"
[ "$($TMUX show -gqv @hook)" = yes ] || fail "no window-layout-changed"

# It is refused for a floating pane.
$TMUX break-pane -W -s %2 2>/dev/null && fail "floating pane accepted"
$TMUX break-pane -W -s %2 2>&1 | grep -q 'pane is already floating' || fail "no already floating error"

# Default size and position, and -d keeps the active pane.
$TMUX break-pane -W -d -s %1 || fail "break-pane -W -d"
[ "$(info %1)" = "40x6+4+2 f1 a0 z0" ] || fail "defaults: '$(info %1)'"
[ "$(info %2)" = "28x8+6+4 f1 a1 z1" ] || fail "-d: active changed: '$(info %2)'"
[ "$(info %0)" = "80x24+0+0 f0 a0 z3" ] || fail "last tiled: '$(info %0)'"

# The last tiled pane can be floated as well.
$TMUX break-pane -W -s %0 || fail "last tiled pane"
[ "$(info %0 | cut -d' ' -f2)" = f1 ] || fail "last tiled pane not floating"

# Errors: zoomed window, sizes that are not valid.
stop_server $TMUX
sleep 1
$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX splitw -h 'sleep 100' || fail "splitw 3"
$TMUX resize-pane -Z -t %1 || fail "zoom"
$TMUX break-pane -W -s %1 2>&1 | grep -q "can't float a pane while window is zoomed" || fail "no zoom error"
$TMUX resize-pane -Z -t %1 || fail "unzoom"
$TMUX break-pane -W -s %1 -x 0 2>&1 | grep -q 'failed to float pane: invalid width' || fail "no invalid width"
$TMUX break-pane -W -s %1 -x abc 2>&1 | grep -q 'failed to float pane: position' || fail "no position error"
$TMUX break-pane -W -s %1 -X 99999999999 2>&1 | grep -q 'failed to float pane: position' || fail "no position error 2"
[ "$(info %1 | cut -d' ' -f2)" = f0 ] || fail "pane floated after an error"

# A negative position and a huge size do not stop the server.
$TMUX break-pane -W -s %1 -x 30 -y 10 -X -20 -Y -8 || fail "negative position"
$TMUX break-pane -W -s %0 -x 5000 -y 5000 -X 1 -Y 1 || fail "huge size"
$TMUX list-panes >/dev/null || fail "server stopped"

# A floating pane that moves to a window of its own stays floating, at the same
# place.
id=$($TMUX new-pane -dPF '#{pane_id}' -x 30 -y 8 -X 12 -Y 4 'sleep 100') ||
    fail "new-pane"
geom='#{pane_floating_flag}:#{pane_width}:#{pane_height}:#{pane_left}:#{pane_top}'
was=$($TMUX display -p -t "$id" "$geom")
$TMUX break-pane -d -s "$id" || fail "break-pane of a floating pane"
got=$($TMUX display -p -t "$id" "$geom")
[ "$got" = "$was" ] || fail "broken out floating pane: '$got', was '$was'"

$TMUX kill-server 2>/dev/null
exit 0
