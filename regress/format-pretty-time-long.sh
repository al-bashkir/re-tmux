#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 gives nothing for a month name of more than a few bytes.

# A pretty time keeps a long month name of the locale.

PATH=/bin:/usr/bin
TERM=screen
TZ=UTC
LC_ALL=mn_MN.utf8
export TERM TZ LC_ALL

# The month names of this locale are longer than 8 bytes.
locale -a 2>/dev/null | grep -qx 'mn_MN.utf8' || exit 0

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null
trap '$TMUX kill-server 2>/dev/null' 0
trap 'exit 1' 1 2 3 15

$TMUX new-session -d || exit 1
$TMUX set -g @ts 86400 || exit 1

expected=$(date -d @86400 +%h%y)
actual=$($TMUX display-message -p '#{t/p:@ts}') || exit 1
if [ "$actual" != "$expected" ]; then
	printf 'expected: %s\nactual: %s\n' "$expected" "$actual"
	exit 1
fi

exit 0
