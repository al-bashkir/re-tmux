#!/bin/sh

# An APC string sets the pane title only if allow-set-title is on, as OSC 2.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x80 -y24 "cat" || exit 1
$TMUX set -g remain-on-exit on

# title option-value apc-or-osc
do_test() {
	$TMUX set -g allow-set-title "$2"
	$TMUX select-pane -T initial
	$TMUX splitw "printf '$3'; sleep 5"
	sleep 0.5
	got=$($TMUX display -p -t:.1 '#{pane_title}')
	$TMUX kill-pane -t:.1
	[ "$got" = "$1" ] || { echo "allow-set-title $2: $got, want $1"; exit 1; }
}

do_test "from-apc" on '\033_from-apc\033\\\\'
do_test "from-osc" on '\033]2;from-osc\033\\\\'
# A new pane has the name of the host as its title, not the string.
do_test "$($TMUX display -p '#{host}')" off '\033_from-apc\033\\\\'
do_test "$($TMUX display -p '#{host}')" off '\033]2;from-osc\033\\\\'
# With image support, an APC string that starts with G is for the Kitty
# graphics protocol and is never a title. A lone G is a title.
if [ "$($TMUX display -p '#{image_support}')" = 1 ]; then
	do_test "$($TMUX display -p '#{host}')" on '\033_Gi=31,a=q\033\\\\'
	do_test "G" on '\033_G\033\\\\'
fi

$TMUX kill-server 2>/dev/null
exit 0
