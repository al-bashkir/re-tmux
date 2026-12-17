#!/bin/sh

# display-message with a text that has bytes that are not valid UTF-8 (here
# 0x80): a control client gets the bytes in %message (a control client shows
# them as the octal escape \200), and a message with no client goes to the log
# with the same bytes. This is as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y12 -s a 'sleep 100' || exit 1

bad=$(printf 'x\200y')
$TMUX set -g @bad "$bad" || fail "set @bad"

# A control client gets the bytes in %message.
out=$(printf 'display-message "#{@bad}"\n' | $TMUX -C attach-session -t a 2>&1)
printf '%s\n' "$out" | LC_ALL=C grep -a -x -F -- '%message x\200y' >/dev/null ||
	fail "control client: '$(printf %s "$out" | od -c | head -5)'"

# With no client the message goes to the log (a hook has no client).
$TMUX set-hook -g window-linked 'display-message "#{@bad}"' || fail "set-hook"
$TMUX new-window -d -t a: sleep 100 || fail "new-window"
n=0
while ! $TMUX show-messages 2>&1 | LC_ALL=C grep -a -q 'message: x'; do
	n=$((n + 1))
	[ $n -lt 50 ] || fail "no message in the log"
	sleep 0.1
done
log=$($TMUX show-messages 2>&1 | LC_ALL=C grep -a 'message: x' | LC_ALL=C sed -e 's/^.*message: //')
[ "$log" = "$bad" ] || fail "log: '$(printf %s "$log" | od -c | head -3)'"

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
