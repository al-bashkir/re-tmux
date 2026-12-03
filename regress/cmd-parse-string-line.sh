#!/bin/sh

# Line numbers in a command file count the newlines inside a quoted string.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp) || exit 1
trap "rm -f $TMP" 0 1 15
cat <<'EOT' >$TMP
set -g @a "x
y
z"
no-such-command
EOT

$TMUX -f/dev/null new -d || exit 1
OUT=$($TMUX source $TMP 2>&1)
[ "$OUT" = "$TMP:4: unknown command: no-such-command" ] || {
	echo "got: $OUT"
	exit 1
}

$TMUX kill-server 2>/dev/null
exit 0
