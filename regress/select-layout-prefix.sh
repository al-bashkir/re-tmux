#!/bin/sh

# A layout string must start with a 5 character prefix (4 hex digits and a
# comma). A shorter checksum used to be accepted, with the first character of
# the layout skipped.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x 37 -y 24 || exit 1
$TMUX splitw -h || exit 1

# The checksum of this body is 02c8, with a leading 0.
body='37x24,0,0{18x24,0,0,0,18x24,19,0,1}'
$TMUX selectl "02c8,$body" || exit 1

# Without the leading 0 the prefix is 4 characters. With one more character
# before the body, skipping 5 characters would find the right checksum.
$TMUX selectl "2c8,X$body" 2>/dev/null && exit 1
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
