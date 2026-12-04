#!/bin/sh

# An error of a command that an attached client runs shows in its status line
# and is kept in the message log (show-messages) with its bytes that are not
# valid UTF-8, as in tmux 3.8.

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
# The key F5 runs a command that fails with the file name in its error.
$TMUX bind -n F5 load-buffer "/nonexistent/$bad" || fail "bind"
$TMUX2 new -d -x40 -y10 -s a "env TERM=xterm-256color $TMUX -u attach" || fail "new outer"

i=0
while [ $i -lt 50 ]; do
	[ -n "$($TMUX list-clients -F '#{client_name}')" ] && break
	sleep 0.1
	i=$((i + 1))
done
$TMUX2 send-keys -t a F5 || fail "send-keys"

i=0
while [ $i -lt 50 ]; do
	$TMUX show-messages >"$DIR/log" || fail "show-messages"
	LC_ALL=C grep -qaF "message: No such file or directory: /nonexistent/$bad" "$DIR/log" && break
	sleep 0.1
	i=$((i + 1))
done
LC_ALL=C grep -qaF "message: No such file or directory: /nonexistent/$bad" "$DIR/log" || fail "show-messages has no \"message: No such file or directory: /nonexistent/x<0xff>y\": $(LC_ALL=C grep -a nonexistent "$DIR/log" | head -3 | od -c | head -6)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
