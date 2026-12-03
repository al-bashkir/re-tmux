#!/bin/sh

# The format modifier q|a quotes a value so that it is one argument of a
# command, q|e and q (without a flag) keep their own kinds of quoting.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g @x 'a b;c#d' || exit 1
$TMUX set -g @plain 'abc' || exit 1

got=$($TMUX display -p '[#{q|a:@x}]')
[ "$got" = '["a b;c#d"]' ] || fail "q|a: $got"
got=$($TMUX display -p '[#{q|a:@plain}]')
[ "$got" = '[abc]' ] || fail "q|a plain: $got"
got=$($TMUX display -p '[#{q:@x}]')
[ "$got" = '[a\ b\;c\#d]' ] || fail "q: $got"

$TMUX kill-server 2>/dev/null
exit 0
