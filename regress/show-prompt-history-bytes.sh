#!/bin/sh

# show-prompt-history prints each entry as the bytes that are in the history,
# also when they are not valid UTF-8 (here 0x80 and 0xe9). The entries come
# from the history file.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
HF=$D/history
TMUX="$TEST_TMUX -f$D/conf -Ltest"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	rm -rf "$D"
	exit 1
}

echo "set -g history-file $HF" >"$D/conf"
printf 'command:a\200b\ncommand:c\351d\nsearch:s\200\n' >"$HF"

$TMUX new -d -x60 -y10 'sleep 100' || fail "new"

$TMUX show-prompt-history >"$D/out" 2>&1 || fail "show-prompt-history"
printf 'History for command:\n\n1: a\200b\n2: c\351d\n\nHistory for search:\n\n1: s\200\n\n' >"$D/want"
cmp -s "$D/out" "$D/want" || fail "all: '$(od -c <"$D/out" | head -8)'"

$TMUX show-prompt-history -T command >"$D/out" 2>&1 || fail "show-prompt-history -T command"
printf 'History for command:\n\n1: a\200b\n2: c\351d\n\n' >"$D/want"
cmp -s "$D/out" "$D/want" || fail "-T command: '$(od -c <"$D/out" | head -8)'"

$TMUX kill-server 2>/dev/null
rm -rf "$D"
exit 0
