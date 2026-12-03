#!/bin/sh

# A long run of # characters in a format is expanded at once, so the time does
# not grow with the square of the length. Each pair becomes one #; a last odd
# one stays with the character after it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x40 -y10 || exit 1

f=$(mktemp) || exit 1
trap 'rm -f $f' 0
{
	printf "set -g @even '"
	head -c 200000 /dev/zero | tr '\0' '#'
	printf "x'\n"
	printf "set -g @odd '"
	head -c 200001 /dev/zero | tr '\0' '#'
	printf "x'\n"
} >$f
$TMUX source-file $f || exit 1

out=$(timeout 5 $TMUX display-message -p '#{E:@even}' | wc -c)
[ "$out" -eq 100002 ] || {
	echo "even run: $out bytes, expected 100002"
	$TMUX kill-server 2>/dev/null
	exit 1
}

out=$(timeout 5 $TMUX display-message -p '#{E:@odd}' | wc -c)
[ "$out" -eq 100003 ] || {
	echo "odd run: $out bytes, expected 100003"
	$TMUX kill-server 2>/dev/null
	exit 1
}

# The odd # is kept in front of the character that follows it.
[ "$($TMUX display-message -p '#{E:@odd}' | tail -c 3)" = "#x" ] || exit 1
[ "$($TMUX display-message -p '###x')" = "##x" ] || exit 1
[ "$($TMUX display-message -p '####x')" = "##x" ] || exit 1
[ "$($TMUX display-message -p 'a##')" = "a#" ] || exit 1
[ "$($TMUX display-message -p '#')" = "" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
