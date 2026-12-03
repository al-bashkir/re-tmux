#!/bin/sh

# ~ in a command file falls back to the password entry when HOME is unset
# in the global environment (the entry has no value).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp) || exit 1
trap "rm -f $TMP" 0 1 15
echo 'set -g @t ~/x' >$TMP

$TMUX -f/dev/null new -d || exit 1
$TMUX set-environment -gr HOME || exit 1
$TMUX source $TMP || exit 1
case "$($TMUX show -gv @t)" in
/*/x|//x) ;;
*) exit 1 ;;
esac
$TMUX list-sessions >/dev/null || exit 1

$TMUX kill-server 2>/dev/null
exit 0
