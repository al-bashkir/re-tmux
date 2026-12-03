#!/bin/sh

# A prompt with an empty text, a text of 8000 characters, or bytes that are not
# UTF-8 (from -I, from the keys and from the history file) does not stop the
# server and keeps the text as it is.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
ulimit -v 4000000 2>/dev/null
D=$(mktemp -d) || exit 1
LONG=$(head -c 8000 /dev/zero | tr '\0' 'x')
printf 'command:' >"$D/history"
printf '%s' "$LONG" >>"$D/history"
printf '\377\376tail\nsearch:a\377b\n\377\n' >>"$D/history"
echo "set -g history-file $D/history" >"$D/conf"
TMUX="$TEST_TMUX -f$D/conf -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; rm -rf "$D"; exit 1; }
alive() { $TMUX display -p alive >/dev/null 2>&1 || fail "server stopped: $1"; }

$TMUX new -d -x60 -y10 cat || exit 1
$TMUX set -s escape-time 0
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Open a prompt, send keys, leave it, and check that the server is there.
# $1: name; $2: the text for -I; the others: keys.
try() {
	name=$1
	text=$2
	shift 2
	$TMUX command-prompt -b -p '>' -I "$text" "set -g @r '%%'" || fail "$name: command-prompt"
	sleep 0.3
	for k in "$@"; do
		$TMUX2 send-keys "$k"
		sleep 0.05
	done
	sleep 0.3
	alive "$name"
	$TMUX2 send-keys Escape
	sleep 0.3
	alive "$name (Escape)"
}

try empty '' C-a C-e C-w C-y C-k C-u C-t BSpace DC Left Right M-b M-f Tab Up Down
try long "$LONG" C-a C-e M-b M-f C-w C-y C-t BSpace C-a DC C-e Tab Up Down C-u
try invalid "$(printf 'a\377\300\200b\355\240\200c\303')" C-a M-f M-f C-e C-w C-y C-t BSpace Left Right DC Tab
try history "" Up Up Up Up Up Down Down Down Down Down C-a C-e C-w

# Typed: a long text, bytes that are not UTF-8 and the keys that go with them.
$TMUX command-prompt -b -p '>' "set -g @r '%%'" || fail "typed: command-prompt"
sleep 0.3
$TMUX2 send-keys -l "$LONG"
$TMUX2 send-keys -l "$(printf '\377\200\303')"
sleep 0.5
alive "typed"
$TMUX2 send-keys C-w
$TMUX2 send-keys C-y
$TMUX2 send-keys Enter
sleep 0.5
alive "typed (Enter)"

# The history file: the long line and the invalid bytes are lines.
n=$($TMUX show-prompt-history -T command | grep -c '^[0-9]*: ')
[ "$n" -ge 2 ] || fail "history lines: $n"
$TMUX show-prompt-history -T search | grep -q '^1: a' || fail "no search line"

$TMUX kill-server
sleep 1
grep -q '^command:xxxxxxxxxx' "$D/history" || fail "the long line is not saved"
LC_ALL=C grep -q "^search:a$(printf '\377')b\$" "$D/history" || fail "the search line with bad bytes is not saved"

$TMUX2 kill-server 2>/dev/null
rm -rf "$D"
exit 0
