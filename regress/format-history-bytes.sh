#!/bin/sh

# Fails on tmux 3.8 on purpose: extended cells have room for 8 and then double, and a line is larger.

# history_bytes and history_all_bytes count the stored cell entries: 5 bytes
# for a cell and 23 for an extended cell, as tmux packs them.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 \
    "printf 'ab\\033[38;2;1;2;3mXY\\033[m\\n'; exec cat" || exit 1
i=0
until $TMUX capture-pane -p | grep -q '^abXY$'; do
	[ "$i" -lt 50 ] || fail "no output in the pane"
	sleep 0.1
	i=$((i + 1))
done

all=$($TMUX display -p '#{history_all_bytes}')
[ "$all" = "24,1152,20,100,8,184" ] ||
    fail "history_all_bytes is '$all', expected '24,1152,20,100,8,184'"
bytes=$($TMUX display -p '#{history_bytes}')
[ "$bytes" = 1436 ] || fail "history_bytes is '$bytes', expected '1436'"

$TMUX kill-server 2>/dev/null
exit 0
