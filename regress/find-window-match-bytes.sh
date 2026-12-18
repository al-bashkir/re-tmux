#!/bin/sh

# find-window puts the match string in the filter of the tree with its bytes as
# they are, as tmux 3.8 does, also when they are not valid UTF-8. No window or
# title has such a byte, so nothing matches and the tree shows all windows. A
# window that is named like the text that an old retmux build put in the
# filter in place of the bytes ("%s-invalid-utf8") must not match.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="$TEST_TMUX -Ltest2 -f/dev/null"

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

# wait_screen WANT: wait (at most 10 s) until the screen of the outer client
# has a line "(filter:" (WANT = yes) or has none (WANT = no).
wait_screen()
{
	n=0
	while :; do
		if $TMUX2 capture-pane -p -t a | grep -q '(filter:'; then
			[ "$1" = yes ] && return 0
		else
			[ "$1" = no ] && return 0
		fi
		n=$((n + 1))
		[ $n -lt 200 ] || fail "the screen did not get to '$1'"
		sleep 0.05
	done
}

# check WANT ARGS...: find-window ARGS in the window of the attached client, and
# compare the windows in the tree (the names after "N: ", joined by |) with WANT.
# Then leave the tree mode.
check()
{
	want=$1
	shift
	$TMUX find-window -t s:main "$@" || fail "find-window failed"
	wait_screen yes
	got=$($TMUX2 capture-pane -p -t a |
		sed -n 's/^([0-9]*) .*- [0-9]*: \([^:]*\):.*/\1/p' |
		sed 's/\*$//' | tr '\n' '|')
	[ "$got" = "$want" ] || fail "find-window $*: got '$got', want '$want'"
	$TMUX send-keys -t s:main q || fail "send-keys q failed"
	wait_screen no
}

$TMUX new-session -d -x 80 -y 24 -s s -n main sleep 100 || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"
$TMUX new-window -d -t s: -n 'x%s-invalid-utf8y' sleep 100 || fail "new-window failed"
$TMUX new-window -d -t s: -n other sleep 100 || fail "new-window failed"
$TMUX2 new-session -d -x 80 -y 24 -s a \
	"env TERM=xterm-256color LC_ALL=C.UTF-8 $TEST_TMUX -Ltest -u attach -t s" ||
	fail "new-session of the outer server failed"
n=0
while [ "$($TMUX list-clients -F '#{client_session}')" != s ]; do
	n=$((n + 1))
	[ $n -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done

bad=$(printf 'x\377y')

# The filter has the match string: a name that matches shows only that window.
check 'x%s-invalid-utf8y|' -N 'x%s-invalid-utf8y'
# A string that is not UTF-8 matches nothing, so the tree shows all windows.
check 'main|x%s-invalid-utf8y|other|' -N "$bad"
check 'main|x%s-invalid-utf8y|other|' -T "$bad"
check 'main|x%s-invalid-utf8y|other|' -C "$bad"
check 'main|x%s-invalid-utf8y|other|' "$bad"

exit 0
