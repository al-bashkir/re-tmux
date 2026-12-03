#!/bin/sh

# There are two prompt history types, command and search. The types target
# and window-target are gone: -T refuses them, and the lines of an old history
# file go to the command history. The file is read and written as bytes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
HF=$D/history
TMUX="$TEST_TMUX -f$D/conf -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$D"
	exit 1
}

echo "set -g history-file $HF" >"$D/conf"
printf 'command:one\nsearch:two\ntarget:x\n\377\nwindow-target:y\nsearch:\n' >"$HF"

$TMUX new -d -x60 -y10 cat || fail "new"
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || fail "attach"
sleep 1

out=$($TMUX show-prompt-history) || fail "show-prompt-history"
[ "$(echo "$out" | grep -c '^History for ')" = 2 ] || fail "not two sections: $out"
echo "$out" | grep -q '^History for command:' || fail "no command section"
echo "$out" | grep -q '^History for search:' || fail "no search section"
echo "$out" | grep -q '^History for target' && fail "target section"
# Four lines of the command history: one, target:x, the byte 0xff, window-target:y.
c=$($TMUX show-prompt-history -T command | grep -c '^[0-9]*: ')
[ "$c" = 4 ] || fail "$c command lines, want 4"
$TMUX show-prompt-history -T command | grep -q '^2: target:x$' || fail "target:x not a command line"
$TMUX show-prompt-history -T command | grep -q '^4: window-target:y$' || fail "window-target:y not a command line"
# The search line with no text is a line too.
c=$($TMUX show-prompt-history -T search | grep -c '^[0-9]*: ')
[ "$c" = 2 ] || fail "$c search lines, want 2"

for t in target window-target; do
	got=$($TMUX show-prompt-history -T $t 2>&1)
	[ "$got" = "invalid type: $t" ] || fail "show -T $t: '$got'"
	got=$($TMUX clear-prompt-history -T $t 2>&1)
	[ "$got" = "invalid type: $t" ] || fail "clear -T $t: '$got'"
	got=$($TMUX command-prompt -b -T $t 2>&1)
	[ "$got" = "unknown type: $t" ] || fail "command-prompt -T $t: '$got'"
done
$TMUX command-prompt -b -T search || fail "command-prompt -T search"
$TMUX2 send-keys Escape
sleep 0.5

# The byte 0xff and the types come back in the saved file.
$TMUX kill-server
sleep 1
LC_ALL=C grep -q "^command:$(printf '\377')\$" "$HF" || fail "0xff line not saved"
LC_ALL=C grep -q '^command:target:x$' "$HF" || fail "target:x not saved as command"
LC_ALL=C grep -q '^search:two$' "$HF" || fail "search line not saved"

$TMUX2 kill-server 2>/dev/null
rm -rf "$D"
exit 0
