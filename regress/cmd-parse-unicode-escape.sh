#!/bin/sh

# \uXXXX and \UXXXXXXXX in a command file use all of their hex digits.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp) || exit 1
trap "rm -f $TMP" 0 1 15
cat <<'EOT' >$TMP
set -g @x "A"
set -g @y "\U00000042"
EOT

$TMUX -f/dev/null new -d || exit 1
$TMUX source $TMP || exit 1
[ "$($TMUX show -gv @x)" = "A" ] || exit 1
[ "$($TMUX show -gv @y)" = "B" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
