#!/bin/sh

# display-menu -b sets the border lines of the menu (here double lines), and an
# unknown name is an error.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX -f/dev/null new -d -x80 -y24 cat || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
err=$($TMUX display-menu -b nonsense -x0 -y0 'item one' a true 2>&1)
case "$err" in
*"menu-border-lines"*) ;;
*) fail "no error for an unknown border: '$err'" ;;
esac
$TMUX display-menu -b double -x0 -y0 'item one' a true >/dev/null 2>&1 &
sleep 1
out=$($TMUX2 capture-pane -p | sed -n 1p)
case "$out" in
*"╔"*) ;;
*) fail "no double line corner: '$out'" ;;
esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
