#!/bin/sh

# A message of display-message that shows in the status line of a client is
# kept in the message log (show-messages) with its bytes that are not valid
# UTF-8, as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

bad=$(printf 'x\377y')

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap 'rm -rf "$DIR"' 0 1 15

$TMUX new -d -x40 -y10 -s main cat || fail "new"
$TMUX2 new -d -x40 -y10 -s a "env TERM=xterm-256color $TMUX -u attach" || fail "new outer"

# Wait for the client, then show a message in its status line.
i=0
client=
while [ $i -lt 50 ]; do
	client=$($TMUX list-clients -F '#{client_name}')
	[ -n "$client" ] && break
	sleep 0.1
	i=$((i + 1))
done
[ -n "$client" ] || fail "no client"
$TMUX display-message -c "$client" -d 0 "$bad" || fail "display-message"

$TMUX show-messages >"$DIR/log" || fail "show-messages"
LC_ALL=C grep -qaF "message: $bad" "$DIR/log" || fail "show-messages has no 'message: x<0xff>y': $(od -c "$DIR/log" | grep -a 'm   e   s   s   a   g   e' | head -3)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
