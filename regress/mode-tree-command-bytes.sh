#!/bin/sh

# Fails on tmux 3.8 on purpose: the targets of a tree mode have the session ID
# The command that a tree mode runs for an item keeps its bytes. A byte that is
# not UTF-8 (\200) in the command of choose-tree, and the name of the item that
# replaces %1 in it, reach the command as they are: the option that the
# command sets holds the bytes.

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

$TMUX new-session -d -s a -x 80 -y 24 -n a1 cat || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"
$TMUX set -g @picked '' || fail "set @picked failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
OUTER=$($TMUX2 list-panes -F '#{pane_id}' | head -n 1)
[ -n "$OUTER" ] || fail "no outer pane"

# picked WANT: wait (at most 5 s) until the bytes of @picked are WANT (in hex).
picked()
{
	n=0
	while [ "$($TMUX show -gv @picked | od -An -v -tx1 | tr -d ' \n')" != "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "picked '$($TMUX show -gv @picked | od -An -v -tx1 | tr -d ' \n')', want '$1'"
		sleep 0.1
	done
}

# The byte \200 is in the command.
$TMUX choose-tree -N -t a:0 "$(printf 'set -g @picked "a\200b"')" ||
	fail "choose-tree failed"
sleep 0.3
$TMUX2 send-keys -t "$OUTER" Enter || fail "send-keys failed"
picked 6180620a

# The byte \351 is in the command, and the name of the item ($0:0.) is in it too.
$TMUX set -g @picked '' || fail "set @picked failed"
$TMUX copy-mode -q -t a:0 || fail "copy-mode -q failed"
$TMUX choose-tree -N -w -t a:0 "$(printf 'set -g @picked "\351%%%%"')" ||
	fail "choose-tree -w failed"
sleep 0.3
$TMUX2 send-keys -t "$OUTER" Enter || fail "send-keys failed"
picked e924303a302e0a
