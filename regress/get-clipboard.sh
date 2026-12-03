#!/bin/sh

# The option get-clipboard says what happens when a pane asks for the clipboard
# with OSC 52 ?: off ignores it, buffer answers with the newest paste buffer
# (the default), request asks the terminal of the client and sends its answer
# to the pane, both also makes a paste buffer of the answer.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }
# base64 of "innerdata" and "outerdata"
INNER=aW5uZXJkYXRh
OUTER=b3V0ZXJkYXRh

# The pane asks for the clipboard and keeps what it gets, in hex.
ask() {
	: >"$OUT"
	$TMUX respawn-pane -k "stty raw -echo; printf '\033]52;;?\033\\\\'; cat >$OUT" || exit 1
	sleep 1.5
	tr -d '\0' <"$OUT" | od -An -c | tr -d ' \n'
}

$TMUX2 new -d -x40 -y10 'sleep 100' || exit 1
$TMUX2 set -g set-clipboard on || exit 1
$TMUX2 set-buffer outerdata || exit 1
$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g set-clipboard on || exit 1
$TMUX set-buffer innerdata || exit 1
$TMUX2 new-window -d "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest -T clipboard attach" || exit 1
sleep 1
$TMUX2 select-window -t:1

[ "$($TMUX show -gv get-clipboard)" = buffer ] || fail "default: $($TMUX show -gv get-clipboard)"

$TMUX set -g get-clipboard off || fail "no option get-clipboard"
got=$(ask)
[ -z "$got" ] || fail "off: '$got'"

$TMUX set -g get-clipboard buffer || exit 1
got=$(ask)
case "$got" in
*"$INNER"*) ;;
*) fail "buffer: '$got'" ;;
esac

$TMUX set -g get-clipboard request || exit 1
got=$(ask)
case "$got" in
*"$OUTER"*) ;;
*) fail "request: '$got'" ;;
esac
[ "$($TMUX show-buffer)" = innerdata ] || fail "request made a buffer: $($TMUX show-buffer)"

$TMUX set -g get-clipboard both || exit 1
got=$(ask)
case "$got" in
*"$OUTER"*) ;;
*) fail "both: '$got'" ;;
esac
[ "$($TMUX show-buffer)" = outerdata ] || fail "both made no buffer: $($TMUX show-buffer)"

exit 0
