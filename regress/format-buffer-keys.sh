#!/bin/sh

. ./regress-common.inc

# The formats of a paste buffer: name, size, sample, full text (up to a NUL),
# creation time, and the buffers in a list in the order that they were made.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set-buffer -b one 'first buffer' || exit 1
$TMUX set-buffer -b two 'second' || exit 1
$TMUX set-buffer -b three "$(printf 'a\tb\nc')" || exit 1

list=$($TMUX list-buffers -F '#{buffer_name}:#{buffer_size}:#{buffer_sample}')
want='three:5:a\tb\nc
two:6:second
one:12:first buffer'
[ "$list" = "$want" ] || fail "list-buffers: '$list'"

list=$($TMUX list-buffers -F '#{buffer_full}')
want='a_b_c
second
first buffer'
[ "$list" = "$want" ] || fail "buffer_full: '$list'"

for t in $($TMUX list-buffers -F '#{buffer_created}'); do
	case $t in
	'' | *[!0-9]*) fail "buffer_created: '$t'" ;;
	esac
done

# Outside a list there is no buffer.
[ -z "$($TMUX display -p '#{buffer_name}#{buffer_size}#{buffer_sample}#{buffer_full}#{buffer_created}')" ] ||
	fail "display-message has a buffer"

# A buffer that is deleted is gone from the list, and the order stays.
$TMUX delete-buffer -b two || exit 1
list=$($TMUX list-buffers -F '#{buffer_name}')
[ "$list" = "three
one" ] || fail "after delete-buffer: '$list'"

# The buffer in a choose-buffer format and a sorted list.
list=$($TMUX list-buffers -O name -F '#{buffer_name}')
[ "$list" = "one
three" ] || fail "sorted by name: '$list'"

stop_server $TMUX
exit 0
