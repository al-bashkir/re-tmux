#!/bin/sh

# A message is drawn with message-format (#{message}) in the area given by the
# width and align of message-style, over the rest of the status line. The
# width can be a percentage.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

# The column (1 is the first) of "hello" in the last line of the screen.
column() {
	$TMUX2 capture-pane -p -t 0 | tail -1 | awk '{print index($0, "hello")}'
}

$TMUX display-message -d 0 hello || exit 1
sleep 1
[ "$(column)" = 1 ] || fail "default: $(column)"

$TMUX set -g message-style 'width=20,align=right' || exit 1
$TMUX display-message -d 0 hello || exit 1
sleep 1
[ "$(column)" -gt 20 ] || fail "width=20 align=right: $(column)"

$TMUX set -g message-style 'width=50%,align=right' || exit 1
case "$($TMUX show -gv message-style)" in
*width=50%*) ;;
*) fail "width=50% not kept: $($TMUX show -gv message-style)" ;;
esac
$TMUX set -g message-style 'width=101%' 2>/dev/null && fail "width=101% accepted"
$TMUX display-message -d 0 hello || exit 1
sleep 1
[ "$(column)" -gt 20 ] || fail "width=50%: $(column)"

# The message is drawn through message-format.
$TMUX set -g message-style default || exit 1
$TMUX set -g message-format '<#{message}>' || exit 1
$TMUX display-message -d 0 hello || exit 1
sleep 1
$TMUX2 capture-pane -p -t 0 | tail -1 | grep -q '<hello>' || fail "message-format"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
