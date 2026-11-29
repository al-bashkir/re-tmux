#!/bin/sh

# Panes get IUTF8 set on their tty (tmux sets it wherever IUTF8 exists).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMP=$(mktemp)
trap "rm -f $TMP" 0 1 15
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d "stty -a >$TMP" || exit 1
sleep 1
grep -q -- '-iutf8' $TMP && exit 1
grep -qw 'iutf8' $TMP || exit 1

$TMUX kill-server 2>/dev/null
exit 0
