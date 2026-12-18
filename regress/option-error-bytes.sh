#!/bin/sh

# The error of set-option for an invalid style or colour shows the value byte
# for byte, also when it has bytes that are not valid UTF-8 (here 0xff and
# 0x80), as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y12 'sleep 100' || exit 1

ff=$(printf '\377')
b80=$(printf '\200')

for v in "colou${ff}1" "fg=${b80}" "fg=a${ff}b${b80}"; do
	out=$($TMUX set -g status-style "$v" 2>&1)
	[ "$out" = "invalid style: $v" ] ||
		fail "status-style: '$(printf %s "$out" | od -c | head -3)'"
done
for v in "colou${ff}1" "${b80}" "#a${b80}1234"; do
	out=$($TMUX set -g cursor-colour "$v" 2>&1)
	[ "$out" = "invalid colour: $v" ] ||
		fail "cursor-colour: '$(printf %s "$out" | od -c | head -3)'"
done

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
