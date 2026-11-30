#!/bin/sh

# A single # at the end of a format is dropped and the format ends there.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# chk format want
chk() {
	got=$($TMUX display -p "$1")
	[ "$got" = "$2" ] || fail "'$1': got '$got', want '$2'"
}

$TMUX new -d -x40 -y10 cat || exit 1
chk '#' ''
chk 'a#' 'a'
chk '#{pane_width}#' '40'

$TMUX kill-server 2>/dev/null
exit 0
