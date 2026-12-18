#!/bin/sh

# find-window -C -N (the content of the panes or the name of the window) makes
# the filter "#{||:#{C:hello},#{m:*hello*,#{window_name}}}". retmux made a
# filter with doubled braces that matched nothing, so the tree showed all
# windows.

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

# check WANT ARGS...: find-window ARGS in the window of the attached client,
# and compare the lines of the tree (without the keys, and joined by |) with
# WANT. Then leave the tree mode.
check()
{
	want=$1
	shift
	$TMUX find-window -t s3:main "$@" || fail "find-window $* failed"
	wait_screen yes
	got=$($TMUX2 capture-pane -p -t a | sed -n '1,/^┌/p' |
		sed '$d; s/^([^)]*) *//; s/ *$//; /^$/d' | tr '\n' '|')
	[ "$got" = "$want" ] || fail "find-window $*: got '$got', want '$want'"
	$TMUX send-keys -t s3:main q || fail "send-keys q failed"
	wait_screen no
}

$TMUX new-session -d -x 80 -y 24 -s s1 -n hello \
	'printf "one\n"; sleep 100' || fail "new-session s1 failed"
$TMUX set -g status off || fail "set status failed"
$TMUX new-window -d -t s1: -n beta 'printf "hello again\n"; sleep 100' ||
	fail "new-window beta failed"
$TMUX new-window -d -t s1: -n gamma 'printf "two\n"; sleep 100' ||
	fail "new-window gamma failed"
$TMUX new-session -d -x 80 -y 24 -s s3 -n main sleep 100 ||
	fail "new-session s3 failed"
$TMUX2 new-session -d -x 80 -y 24 -s a \
	"env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t s3" ||
	fail "new-session of the outer server failed"
for p in s1:hello s1:beta s1:gamma; do
	$TMUX select-pane -t $p -T "t-$p" || fail "select-pane failed"
	n=0
	while [ -z "$($TMUX capture-pane -p -t $p | grep .)" ]; do
		n=$((n + 1))
		[ $n -lt 200 ] || fail "no content in $p"
		sleep 0.05
	done
done
n=0
while [ "$($TMUX list-clients -F '#{client_session}')" != s3 ]; do
	n=$((n + 1))
	[ $n -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done

# The window "hello" matches by its name, the window "beta" by its content.
check '- s1: 3 windows|├─→ - 0: hello*: "t-s1:hello"|│   └─→ 0: sleep*: "t-s1:hello"|└─→ - 1: beta: "t-s1:beta"|└─→ 0: sleep*: "t-s1:beta"|' -CN hello
check '- s1: 3 windows|├─→ - 0: hello*: "t-s1:hello"|│   └─→ 0: sleep*: "t-s1:hello"|└─→ - 1: beta: "t-s1:beta"|└─→ 0: sleep*: "t-s1:beta"|' -NC hello
# Case counts: the name "hello" does not match HELLO.
check '- s1: 3 windows|└─→ - 1: beta: "t-s1:beta"|└─→ 0: sleep*: "t-s1:beta"|' -CN 'hello a*'
check '- s1: 3 windows|├─→ - 0: hello*: "t-s1:hello"|│   └─→ 0: sleep*: "t-s1:hello"|└─→ - 1: beta: "t-s1:beta"|└─→ 0: sleep*: "t-s1:beta"|' -CNi HELLO

exit 0
