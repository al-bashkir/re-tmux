#!/bin/sh

# Command output is not escaped (the escape character is not written as \033;
# a client that is not UTF-8 shows it as _), and an empty message is just a
# newline.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d cat || exit 1

got=$($TMUX display -p "$(printf 'a\033b')" | od -An -c | tr -d ' ')
[ "$got" = 'a_b\n' ] || { echo "raw: $got"; exit 1; }

[ "$($TMUX display -p '' | od -An -c | tr -d ' ')" = '\n' ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
