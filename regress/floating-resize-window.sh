#!/bin/sh
# Fails on tmux 3.8 on purpose: a window with only floating panes does not shrink there.

# After the window is resized, a floating pane that is outside the window, or
# too big for it, is moved and made smaller until it is fully inside the window
# (tmux f38558ee12). The border is part of what must fit unless the pane has no
# border. The same holds when the floating pane is the only cell of the layout.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest$$"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# places: the place and size of the panes, one pane after the other.
places() {
	$TMUX list-panes -F '#{pane_id}=#{pane_left}+#{pane_top}:#{pane_width}x#{pane_height}' |
	    tr '\n' ' '
}

expect() {
	[ "$1" = "$2" ] || fail "$3: got '$1', expected '$2'"
}

# fresh: a new server with a window of 80x24 and no status line.
fresh() {
	stop_server $TMUX
	$TMUX new -d -x80 -y24 'sleep 100' || exit 1
	$TMUX set -g status off || fail 'set status failed'
}

# A pane that sticks out to the right and below moves back, and stays moved
# when the window grows again.
fresh
$TMUX new-pane -d -x20 -y8 -X30 -Y5 'sleep 100' || fail 'new-pane failed'
$TMUX resize-window -x 30 -y 12 || fail 'resize-window failed'
expect "$(places)" '%0=0+0:30x12 %1=11+5:18x6 ' 'pane moved into the window'
$TMUX resize-window -x 80 -y 24 || fail 'resize-window failed'
expect "$(places)" '%0=0+0:80x24 %1=11+5:18x6 ' 'pane after the window grows'

# A pane with no border has no border to fit.
fresh
$TMUX new-pane -d -B none -x20 -y8 -X30 -Y5 'sleep 100' || fail 'new-pane failed'
$TMUX resize-window -x 30 -y 12 || fail 'resize-window failed'
expect "$(places)" '%0=0+0:30x12 %1=10+4:20x8 ' 'pane with no border'

# A pane that is bigger than the window is made smaller.
fresh
$TMUX new-pane -d -x60 -y10 -X5 -Y5 'sleep 100' || fail 'new-pane failed'
$TMUX resize-window -x 30 -y 8 || fail 'resize-window failed'
expect "$(places)" '%0=0+0:30x8 %1=1+1:28x6 ' 'pane bigger than the window'

# A window of 3 by 3 leaves one cell and the border.
fresh
$TMUX new-pane -d -x20 -y8 -X30 -Y5 'sleep 100' || fail 'new-pane failed'
$TMUX resize-window -x 3 -y 3 || fail 'resize-window failed'
expect "$(places)" '%0=0+0:3x3 %1=1+1:1x1 ' 'pane in a very small window'

# Every floating pane is moved.
fresh
$TMUX new-pane -d -x20 -y8 -X30 -Y5 'sleep 100' || fail 'new-pane failed'
$TMUX new-pane -d -x10 -y4 -X0 -Y0 'sleep 100' || fail 'new-pane failed'
$TMUX resize-window -x 25 -y 10 || fail 'resize-window failed'
expect "$(places)" '%0=0+0:25x10 %1=6+3:18x6 %2=1+1:8x2 ' 'two floating panes'

# The layout is only a floating pane when the tiled pane is gone.
fresh
$TMUX new-pane -d -x20 -y8 -X30 -Y5 'sleep 100' || fail 'new-pane failed'
$TMUX kill-pane -t %0 || fail 'kill-pane failed'
expect "$(places)" '%1=31+6:18x6 ' 'only a floating pane'
$TMUX resize-window -x 30 -y 12 || fail 'resize-window failed'
expect "$(places)" '%1=11+5:18x6 ' 'only a floating pane after resize-window'

# A window with only floating panes has no smallest size.
fresh
$TMUX new-pane -d -x20 -y8 -X30 -Y5 'sleep 100' || fail 'new-pane failed'
$TMUX new-pane -d -x10 -y4 -X0 -Y0 'sleep 100' || fail 'new-pane failed'
$TMUX kill-pane -t %0 || fail 'kill-pane failed'
$TMUX resize-window -x 30 -y 12 || fail 'resize-window failed'
expect "$($TMUX display -p '#{window_width}x#{window_height}')" '30x12' \
    'window with only floating panes'
$TMUX resize-window -x 80 -y 24 || fail 'resize-window failed'
expect "$($TMUX display -p '#{window_width}x#{window_height}')" '80x24' \
    'window with only floating panes, again'

$TMUX kill-server
exit 0
