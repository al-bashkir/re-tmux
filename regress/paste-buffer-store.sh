#!/bin/sh

# The list of paste buffers: the newest is the first, an automatic buffer
# is deleted when there are too many of them, a buffer that is renamed is
# no longer automatic, a name that exists is replaced, and the events that
# a control client sees come in the order delete, then change. This is what
# tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# names: the buffer names, newest first, on one line.
names() { $TMUX lsb -F '#{buffer_name}' | tr '\n' ' '; }
# check NAME WANT GOT
check() { [ "$3" = "$2" ] || fail "$1: got '$3', want '$2'"; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

# A name that is taken is skipped by the names of automatic buffers.
$TMUX set-buffer -b buffer0 named || fail "set -b buffer0"
$TMUX set-buffer auto1 || fail "set auto1"
$TMUX set-buffer auto2 || fail "set auto2"
check "names" "buffer2 buffer1 buffer0 " "$(names)"
check "show buffer1" "auto1" "$($TMUX show-buffer -b buffer1)"
check "show top" "auto2" "$($TMUX show-buffer)"

# Too many automatic buffers: the oldest automatic buffer goes, a named buffer stays.
$TMUX set -g buffer-limit 2 || fail "set buffer-limit"
$TMUX set-buffer auto3 || fail "set auto3"
check "limit names" "buffer3 buffer2 buffer0 " "$(names)"
$TMUX delete-buffer -b buffer3 || fail "delete-buffer"
$TMUX delete-buffer -b buffer2 || fail "delete-buffer"
check "after delete" "buffer0 " "$(names)"

# A buffer that is renamed is no longer automatic: it does not count for the limit.
$TMUX set-buffer one || fail "set one"
$TMUX set-buffer two || fail "set two"
check "two automatic" "buffer5 buffer4 buffer0 " "$(names)"
$TMUX set-buffer -b buffer4 -n kept || fail "rename"
$TMUX set-buffer three || fail "set three"
check "after rename" "buffer6 buffer5 kept buffer0 " "$(names)"
check "kept data" "one" "$($TMUX show-buffer -b kept)"

# A rename to a name that exists replaces that buffer.
$TMUX set-buffer -b buffer0 -n kept || fail "rename onto kept"
check "after replace" "buffer6 buffer5 kept " "$(names)"
check "replaced data" "named" "$($TMUX show-buffer -b kept)"

# A buffer that is set again with its name is the newest.
$TMUX set-buffer -b kept again || fail "set kept again"
check "set again" "kept buffer6 buffer5 " "$(names)"
check "set again data" "again" "$($TMUX show-buffer -b kept)"

# Errors.
out=$($TMUX set-buffer -b kept -n '' 2>&1)
check "empty new name" "new name is empty" "$out"
out=$($TMUX set-buffer -b '' data 2>&1)
check "empty name" "empty buffer name" "$out"
out=$($TMUX show-buffer -b '' 2>&1)
check "show empty name" "no buffer " "$out"
out=$($TMUX set-buffer -b nosuch -n x 2>&1)
check "rename unknown" "unknown buffer: nosuch" "$out"
check "names after errors" "kept buffer6 buffer5 " "$(names)"

# Data with no bytes makes no buffer.
$TMUX load-buffer -b empty /dev/null || fail "load-buffer empty"
$TMUX set-buffer -b empty2 '' || fail "set-buffer empty"
check "names after empty" "kept buffer6 buffer5 " "$(names)"

# A control client sees delete before change. A rename onto a name that exists deletes that
# buffer first.
$TMUX delete-buffer -b buffer5; $TMUX delete-buffer -b buffer6
out=$(printf 'set-buffer -b a x\nset-buffer -b a y\nset-buffer -b a -n b\nset-buffer -b b -n kept\ndelete-buffer -b kept\n' |
	$TMUX -C attach 2>&1 | grep -a '^%paste-buffer' | tr '\n' ' ')
want='%paste-buffer-changed a %paste-buffer-deleted a %paste-buffer-changed a %paste-buffer-deleted a %paste-buffer-changed b %paste-buffer-deleted kept %paste-buffer-deleted b %paste-buffer-changed kept %paste-buffer-deleted kept '
check "events" "$want" "$out"

$TMUX kill-server 2>/dev/null
exit 0
