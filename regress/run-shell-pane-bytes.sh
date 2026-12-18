#!/bin/sh

# The output of run-shell -t is put in the pane through the input parser, so a
# byte that is not valid UTF-8 in the output shows as the replacement character
# (U+FFFD), as in tmux 3.8. It does not show as the text "%s-invalid-utf8". The
# same holds for the text "'cmd' returned N" when the command has such a byte.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# mode PANE: whether the pane is in a mode.
mode() { $TMUX display-message -p -t "$1" '#{pane_in_mode}:#{pane_mode}'; }

# inview PANE LINES WANT: wait (at most 5 s) until the pane is in view mode and
# its first LINES lines are WANT (the lines joined with |).
inview()
{
	n=0
	while :; do
		got=$($TMUX capture-pane -p -M -t "$1" | head -n "$2" | paste -s -d '|' -)
		[ "$(mode "$1")" = "1:view-mode" ] && [ "$got" = "$3" ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "pane $1: mode '$(mode "$1")', text '$got', want '$3'"
		sleep 0.1
	done
}

$TMUX new-session -d -s s -x 80 -y 24 cat || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"

fffd=$(printf '\357\277\275')
for byte in '\200' '\351'; do
	$TMUX run-shell -t s:0.0 "printf 'x${byte}y\n'" || fail "run-shell failed"
	inview s:0.0 1 "x${fffd}y"
	$TMUX send-keys -t s:0.0 -X cancel || fail "cancel failed"

	bad=$(printf "x${byte}y")
	$TMUX run-shell -t s:0.0 "exit 3 # $bad" >/dev/null 2>&1
	inview s:0.0 1 "'exit 3 # x${fffd}y' returned 3"
	$TMUX send-keys -t s:0.0 -X cancel || fail "cancel failed"
done

exit 0
