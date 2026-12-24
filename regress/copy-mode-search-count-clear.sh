#!/bin/sh

# Fails on tmux 3.8 on purpose: a search that finds nothing has the count 0.

# When a search finds nothing the count of the earlier search is replaced.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 "printf 'foo foo foo\\n'; cat" || exit 1
sleep 1
$TMUX copy-mode || exit 1
$TMUX send-keys -X search-backward foo || exit 1
sleep 0.5
[ "$($TMUX display -p '#{search_count}')" = 3 ] || fail "count after a match: '$($TMUX display -p '#{search_count}')'"
$TMUX send-keys -X search-backward zzz || exit 1
sleep 0.5
[ "$($TMUX display -p '#{search_count}')" = 0 ] || fail "count after no match: '$($TMUX display -p '#{search_count}')'"

$TMUX kill-server 2>/dev/null
exit 0
