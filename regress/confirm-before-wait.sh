#!/bin/sh

# confirm-before with no -b waits for the answer: the commands after it in the
# same queue run after the key (also when the answer is no), and the command
# that is confirmed runs before them. A client with no session that runs the
# command gets the exit status 0 for yes and 1 for no.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# prompt TEXT: wait (at most 5 s) until the outer screen shows the text.
prompt()
{
	n=0
	until $TMUX2 capture-pane -p | grep -qF "$1"; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "prompt '$1' not shown"
		sleep 0.1
	done
}

# done_file: wait (at most 5 s) until the background command has finished.
finished()
{
	n=0
	while [ ! -f "$OUT/finished" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "the command did not finish"
		sleep 0.1
	done
}

$TMUX new-session -d -s s -x 80 -y 24 cat || fail "new-session failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

# The answer is yes: the command runs, and then the commands after it.
$TMUX set -g @order ""
(
	$TMUX confirm-before -p "go?" "set -ag @order a" \; set -ag @order b
	echo $? >"$OUT/finished"
) &
prompt "go?"
want "waiting" "$($TMUX show-options -gqv @order)" ""
$TMUX2 send-keys y
finished
want "yes" "$($TMUX show-options -gqv @order)" "ab"
want "yes status" "$(cat "$OUT/finished")" "0"

# The answer is no: only the commands after it run.
rm "$OUT/finished"
$TMUX set -g @order ""
(
	$TMUX confirm-before -p "go?" "set -ag @order a" \; set -ag @order b
	echo $? >"$OUT/finished"
) &
prompt "go?"
$TMUX2 send-keys n
finished
want "no" "$($TMUX show-options -gqv @order)" "b"
want "no status" "$(cat "$OUT/finished")" "1"

exit 0
