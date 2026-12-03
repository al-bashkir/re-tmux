#!/bin/sh

# A failed write to stdout or stderr must not panic the client. C stdio
# ignores the error; it happens when a nested client's pty has gone away
# (EIO) or the output is full or closed.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TEST_TMUX -V >/dev/full 2>/dev/null
rc=$?
[ $rc -eq 0 ] || { echo "-V >/dev/full: rc=$rc"; exit 1; }

# No server: "no server running" goes to stderr.
$TMUX ls 2>/dev/full
rc=$?
[ $rc -eq 1 ] || { echo "ls 2>/dev/full: rc=$rc"; exit 1; }
exit 0
