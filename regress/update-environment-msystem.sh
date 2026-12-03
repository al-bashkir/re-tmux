#!/bin/sh

# MSYSTEM is in the default update-environment.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX show -gv update-environment | grep -qx MSYSTEM
rc=$?
$TMUX kill-server 2>/dev/null
exit $rc
