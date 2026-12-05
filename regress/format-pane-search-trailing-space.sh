#!/bin/sh

# #{C:...} cuts the white space at the end of each line of the pane before it
# compares the line: the line "ab   " matches the regex "ab$", and it does not
# match the pattern "ab " (the pattern gets a * at each end). A line that ends
# with other bytes keeps all of them.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 "printf 'one\nab   \nxyz\ncd\t\n'; cat" || exit 1
sleep 1

check() {
	r=$($TMUX display -p "$1")
	if [ "$r" != "$2" ]; then
		echo "$1: got '$r', want '$2'"
		$TMUX kill-server 2>/dev/null
		exit 1
	fi
}
check '#{C/r:ab$}' 2
check '#{C:ab }' 0
check '#{C:ab}' 2
check '#{C/r:xyz$}' 3
check '#{C/r:cd$}' 4

$TMUX kill-server 2>/dev/null
exit 0
