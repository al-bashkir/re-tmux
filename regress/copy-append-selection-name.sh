#!/bin/sh

# copy-mode append-selection puts the new text in front of the automatic buffer
# that was the top one, and replaces it with a buffer of the same name. The
# notifications of a control client name the buffer correctly.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; cat -v "$D/out"; exit 1; }

$TMUX -f/dev/null new -d -x40 -y10 "printf 'line one\\n'; cat" || exit 1
$TMUX set-buffer -b zzzz old || exit 1
$TMUX set-buffer old || exit 1
sleep 1
(
	sleep 1
	$TMUX copy-mode
	$TMUX send-keys -X history-top
	$TMUX send-keys -X start-of-line
	$TMUX send-keys -X select-line
	$TMUX send-keys -X append-selection
	sleep 1
) | $TMUX -C attach >"$D/out" &
wait

grep -a -q '^%paste-buffer-deleted buffer0$' "$D/out" || fail "no %paste-buffer-deleted buffer0"
grep -a -q '^%paste-buffer-changed buffer0$' "$D/out" || fail "no %paste-buffer-changed buffer0"
[ "$($TMUX show-buffer -b buffer0 | head -1)" = "oldline one" ] || fail "buffer0 is: $($TMUX show-buffer -b buffer0 2>&1)"
exit 0
