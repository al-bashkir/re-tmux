#!/bin/sh

# The answers of a prompt replace %1, %2 and so on in the commands that the
# prompt runs, also when the commands are in { }: in the arguments, in the
# values of the flags, and in the commands that are in { } in them (the
# arguments are copied with the answers).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$D"
	exit 1
}

$TMUX new -d -x80 -y24 cat || exit 1
# The keys of the test reach the client of the inner server through this one.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# wait_for WANT: wait until the option @r has the value.
wait_for()
{
	i=0
	while [ $i -lt 50 ]; do
		[ "$($TMUX show -gv @r)" = "$1" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "@r: '$($TMUX show -gv @r)', expected '$1'"
}

# check WANT NAMES LINE: run the prompt command LINE (from a file, so that
# the { } are parsed) and press Enter once for each name in NAMES.
check()
{
	printf '%s\n' "$3" >"$D/c.conf"
	$TMUX set -g @r none
	$TMUX source-file "$D/c.conf" || fail "source-file failed: $3"
	for n in $2; do
		sleep 0.5
		$TMUX2 send-keys Enter
	done
	wait_for "$1"
}

check '[x y]' 1 "command-prompt -b -I 'x y' { set -g @r \"[%1]\" }"
check '<a b>a b' 1 "command-prompt -b -I 'a b' { if-shell -F 1 { set -g @r \"<%1>\" ; set -ga @r \"%1\" } { set -g @r no } }"
check 'q"q' 1 "command-prompt -b -I 'q\"q' { set -g -F @r \"%1\" }"
check "(it'\\''s)" 1 "command-prompt -b -I \"it's\" { set -g @r \"(%%)\" }"
check 'two/one' '1 2' "command-prompt -b -p 'a,b' -I 'one,two' { set -g @r \"%2/%1\" }"

rm -rf "$D"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
