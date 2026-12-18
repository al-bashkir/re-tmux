#!/bin/sh

# #{C:text} gives the number of the first line of the screen of the pane that
# matches (a glob *text* by default, a regular expression with /r, any case with
# /i), or 0 if no line matches or the expression is wrong. The white space at
# the end of a line does not count.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

$TMUX new-session -d -x 80 -y 24 -s s \
	'printf "alpha one\nBeta  two\n  gamma three\n"; sleep 100' ||
	fail "new-session failed"
n=0
while [ "$($TMUX capture-pane -p -t s | grep -c .)" -lt 3 ]; do
	n=$((n + 1))
	[ $n -lt 200 ] || fail "no content in the pane"
	sleep 0.05
done

# check WANT FORMAT: the format must give WANT.
check()
{
	got=$($TMUX display-message -p -t s "$2") || fail "display-message $2 failed"
	[ "$got" = "$1" ] || fail "$2: got '$got', want '$1'"
}

# A glob: the case counts, and a star matches any text.
check 2 '#{C:Beta}'
check 0 '#{C:beta}'
check 1 '#{C:alpha}'
check 1 '#{C:a*e}'
check 0 '#{C:zzz}'
# Any case.
check 2 '#{C/i:beta}'
# A regular expression: the start of the line is the start of the screen line.
check 3 '#{C/r:^ *gamma}'
check 0 '#{C/r:^gamma}'
check 2 '#{C/ri:BETA  T}'
check 1 '#{C/ri:^ALPHA}'
# An expression that is wrong matches nothing.
check 0 '#{C/r:(}'

exit 0
