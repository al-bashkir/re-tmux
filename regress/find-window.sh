#!/bin/sh

# find-window opens the tree mode with a filter that is made from the match
# string: it looks at the name of the window (-N), the content of the panes
# (-C) and the title of the pane (-T), all three when none of them is given.
# The match string is a pattern with * at both ends added (a part of the name
# or title matches), -r makes it a regular expression and -i ignores the
# case. A match string that matches nothing shows the whole tree. The tree
# is read from the screen of an attached client. -Z zooms the window.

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

$TMUX new-session -d -x 80 -y 24 -s s1 -n alpha \
	'printf "hello world\n"; sleep 100' || fail "new-session s1 failed"
$TMUX set -g status off || fail "set status failed"
$TMUX new-window -d -t s1: -n beta 'printf "foo bar\n"; sleep 100' ||
	fail "new-window beta failed"
$TMUX new-window -d -t s1: -n gamma 'printf "baz qux\n"; sleep 100' ||
	fail "new-window gamma failed"
$TMUX new-session -d -x 80 -y 24 -s s2 -n delta \
	'printf "hello again\n"; sleep 100' || fail "new-session s2 failed"
$TMUX new-session -d -x 80 -y 24 -s s3 -n main sleep 100 ||
	fail "new-session s3 failed"
$TMUX2 new-session -d -x 80 -y 24 -s a \
	"env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t s3" ||
	fail "new-session of the outer server failed"

# The windows have the names alpha, beta, gamma, delta and main, the content
# "hello world", "foo bar", "baz qux", "hello again" and nothing, and the
# titles "Alpha pane", "title one", "FOO", "title two" and "main pane".
$TMUX select-pane -t s1:alpha -T 'Alpha pane' || fail "select-pane failed"
$TMUX select-pane -t s1:beta -T 'title one' || fail "select-pane failed"
$TMUX select-pane -t s1:gamma -T 'FOO' || fail "select-pane failed"
$TMUX select-pane -t s2:delta -T 'title two' || fail "select-pane failed"
$TMUX select-pane -t s3:main -T 'main pane' || fail "select-pane failed"
n=0
while [ "$($TMUX list-clients -F '#{client_session}')" != s3 ]; do
	n=$((n + 1))
	[ $n -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done
# The content is on the screen of the panes.
for p in s1:alpha s1:beta s1:gamma s2:delta; do
	n=0
	while [ -z "$($TMUX capture-pane -p -t $p | grep .)" ]; do
		n=$((n + 1))
		[ $n -lt 200 ] || fail "no content in $p"
		sleep 0.05
	done
done

A='- s1: 3 windows|└─→ - 0: alpha*: "Alpha pane"|└─→ 0: sleep*: "Alpha pane"|'
D='- s2: 1 windows|└─→ - 0: delta*: "title two"|└─→ 0: sleep*: "title two"|'
BG='- s1: 3 windows|├─→ - 1: beta: "title one"|│   └─→ 0: sleep*: "title one"|└─→ - 2: gamma: "FOO"|└─→ 0: sleep*: "FOO"|'
ALL='- s1: 3 windows|├─→ - 0: alpha*: "Alpha pane"|│   └─→ 0: sleep*: "Alpha pane"|├─→ - 1: beta: "title one"|│   └─→ 0: sleep*: "title one"|└─→ - 2: gamma: "FOO"|└─→ 0: sleep*: "FOO"|- s2: 1 windows|└─→ - 0: delta*: "title two"|└─→ 0: sleep*: "title two"|- s3: 1 windows (attached)|└─→ - 0: main*: "main pane"|'

# The name of the window.
check "$A" alpha
check "$A" -N alpha
check "$A" -N alp
check "$A" -N 'a?p*'
check "$A" -Nr 'a.p.*'
check "$ALL" -N 'a*'
# The content of the panes.
check "$A$D" -C hello
check "$A$D" -C 'hel*'
# The title of the pane.
check '- s1: 3 windows|└─→ - 1: beta: "title one"|└─→ 0: sleep*: "title one"|'"$D" -T title
check '- s1: 3 windows|└─→ - 1: beta: "title one"|└─→ 0: sleep*: "title one"|' -T '*one'
check "$D" -T 't?tle t*'
# Case, and a regular expression.
check "$BG" -i foo
check "$BG" -r 'ba.'
check '- s1: 3 windows|├─→ - 0: alpha*: "Alpha pane"|│   └─→ 0: sleep*: "Alpha pane"|├─→ - 1: beta: "title one"|│   └─→ 0: sleep*: "title one"|└─→ - 2: gamma: "FOO"|└─→ 0: sleep*: "FOO"|' -ri 'FOO|ALPHA'
# More than one of -C, -N and -T.
check "$A$D" -CNT hello
check "$A$D" -CT hello
# Without -i the case counts, so "foo" does not match the title FOO, and
# nothing matches: the whole tree.
check "$ALL" -NT foo
check "$ALL" nomatch

$TMUX2 kill-server || fail "kill-server of the outer server failed"

# -Z zooms the window while the tree mode is on.
$TMUX new-window -d -t s1: -n zz sleep 100 || fail "new-window zz failed"
$TMUX split-window -d -t s1:zz sleep 100 || fail "split-window failed"
z=$($TMUX display-message -p -t s1:zz.0 '#{window_zoomed_flag}')
[ "$z" = 0 ] || fail "zz is zoomed: '$z'"
$TMUX find-window -Z -t s1:zz.0 x || fail "find-window -Z failed"
got=$($TMUX display-message -p -t s1:zz.0 \
	'#{window_zoomed_flag} #{pane_mode} #{pane_index}')
[ "$got" = '1 tree-mode 0' ] || fail "find-window -Z: got '$got'"

# Errors.
got=$($TMUX find-window -t nowin foo 2>&1)
[ "$got" = "can't find pane: nowin" ] || fail "bad target: '$got'"
got=$($TMUX find-window -x foo 2>&1)
[ "$got" = "command find-window: unknown flag -x" ] || fail "bad flag: '$got'"
got=$($TMUX find-window 2>&1)
[ "$got" = "command find-window: too few arguments (need at least 1)" ] ||
	fail "no argument: '$got'"
got=$($TMUX find-window a b 2>&1)
[ "$got" = "command find-window: too many arguments (need at most 1)" ] ||
	fail "two arguments: '$got'"

exit 0
