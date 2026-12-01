#!/bin/sh

# An environment assignment in a command file is limited to 16384 bytes
# (NAME= included).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp) || exit 1
trap "rm -f $TMP" 0 1 15
FILL=$(awk 'BEGIN { for (i = 0; i < 16382; i++) printf "a" }')

$TMUX -f/dev/null new -d || exit 1

# One at the limit works.
echo "A=$FILL" >$TMP
$TMUX source $TMP || exit 1
[ "$($TMUX show-environment -g A|wc -c)" -eq 16385 ] || exit 1

# One over the limit is refused, plain or hidden.
echo "B=${FILL}a" >$TMP
OUT=$($TMUX source $TMP 2>&1)
[ "$OUT" = "$TMP:1: environment variable is too long" ] || {
	echo "got: $OUT"
	exit 1
}
echo "%hidden C=${FILL}a" >$TMP
OUT=$($TMUX source $TMP 2>&1)
[ "$OUT" = "$TMP:1: environment variable is too long" ] || {
	echo "got: $OUT"
	exit 1
}
$TMUX show-environment -g B 2>/dev/null && exit 1
$TMUX show-environment -gh C 2>/dev/null && exit 1

$TMUX kill-server 2>/dev/null
exit 0
