#!/bin/sh

# The sort orders of the modes come from one list per mode: buffers are
# creation (newest first), name or size (smallest first), the tree is index,
# name or activity and clients are name, size, creation or activity. The O key
# cycles through the list, and the title shows the order (tree-mode used "time"
# for activity and buffer mode used "time" for creation before).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The title of the mode on the outer screen: "(sort: <order>[, reversed])".
sort_title() { $TMUX2 capture-pane -p | grep -o '(sort: [a-z, ]*)' | head -1; }
# check_title expected-order
check_title() {
	got=$(sort_title)
	[ "$got" = "(sort: $1)" ] || fail "$2: title '$got', want '(sort: $1)'"
}
# cycle name order...: press O and check the order in the title each time.
cycle() {
	name=$1; shift
	for want in "$@"; do
		$TMUX2 send-keys O
		sleep 0.3
		check_title "$want" "$name O"
	done
}
# pick name args: open choose-buffer and give the buffer on the first line.
pick() {
	$TMUX choose-buffer -t 0 "$@" "set -g @picked '%%'" || exit 1
	sleep 0.3
	$TMUX2 send-keys Enter
	sleep 0.3
	got=$($TMUX show -gv @picked)
	$TMUX set -gu @picked
}

$TMUX new -d -s s -x80 -y24 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set-buffer -b bb x || exit 1
sleep 0.1
$TMUX set-buffer -b aa xxxxx || exit 1
sleep 0.1
$TMUX set-buffer -b cc xxx || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Buffers: the default is creation, newest first (cc, aa, bb).
$TMUX choose-buffer -t 0 || exit 1
sleep 0.3
check_title creation "choose-buffer default"
$TMUX2 send-keys q
sleep 0.3
pick
[ "$got" = cc ] || fail "default: picked '$got', want cc"
pick -O name
[ "$got" = aa ] || fail "-O name: picked '$got', want aa"
$TMUX choose-buffer -t 0 -O name || exit 1
sleep 0.3
check_title name "choose-buffer -O name"
$TMUX2 send-keys q
sleep 0.3
pick -O size
[ "$got" = bb ] || fail "-O size: picked '$got', want bb (smallest first)"
pick -O size -r
[ "$got" = aa ] || fail "-O size -r: picked '$got', want aa"
pick -O creation -r
[ "$got" = bb ] || fail "-O creation -r: picked '$got', want bb"
# The order cycles: creation, name, size, creation. r reverses.
$TMUX choose-buffer -t 0 || exit 1
sleep 0.3
cycle choose-buffer name size creation name
$TMUX2 send-keys r
sleep 0.3
check_title "name, reversed" "choose-buffer r"
$TMUX2 send-keys q
sleep 0.3

# Tree: the default is index; activity was called time.
$TMUX choose-tree -t 0 || exit 1
sleep 0.3
check_title index "choose-tree default"
$TMUX2 send-keys q
sleep 0.3
$TMUX choose-tree -t 0 -O activity || exit 1
sleep 0.3
check_title activity "choose-tree -O activity"
$TMUX2 send-keys q
sleep 0.3
# The O key goes on from index to name and activity (3.8 has one more order
# after activity, so do not wrap).
$TMUX choose-tree -t 0 || exit 1
sleep 0.3
cycle choose-tree name activity
$TMUX2 send-keys q
sleep 0.3

# Clients: name, size, creation, activity.
$TMUX choose-client -t 0 || exit 1
sleep 0.3
check_title name "choose-client default"
cycle choose-client size creation activity name

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
