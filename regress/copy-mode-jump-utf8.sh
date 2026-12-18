#!/bin/sh

# The jump commands of copy mode find a UTF-8 character, also a wide one.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)

fail()
{
	echo "$1"
	[ -z "$TMUX" ] || $TMUX kill-server 2>/dev/null
	exit 1
}

check_cursor()
{
	expected=$1
	actual=$($TMUX display-message -p '#{copy_cursor_x}')
	[ "$actual" = "$expected" ] ||
	    fail "$mode: $2: expected cursor $expected, got $actual"
}

for mode in emacs vi; do
	TMUX="$TEST_TMUX -Ljump-utf8-$mode-$$ -f/dev/null"
	$TMUX kill-server 2>/dev/null
	# Cells: a0 b1 (wide)2-3 c4 d5 (e acute)6 e7 f8 (wide)9-10
	$TMUX new-session -d -x20 -y5 \
	    "printf 'ab\344\270\255cd\303\251ef\344\270\255\n'; exec cat" ||
	    fail "$mode: new-session failed"
	n=0
	until $TMUX capture-pane -p | grep -q 'cd' ; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$mode: the text did not appear"
		sleep 0.05
	done
	$TMUX set-option -g window-size manual || fail "$mode: set size failed"
	$TMUX set-window-option -g mode-keys "$mode" ||
	    fail "$mode: set mode-keys failed"
	$TMUX copy-mode || fail "$mode: copy-mode failed"

	$TMUX send-keys -X history-top || fail "$mode: history-top failed"
	$TMUX send-keys -X start-of-line || fail "$mode: start-of-line failed"
	check_cursor 0 start

	$TMUX send-keys -X jump-forward 中 || fail "$mode: jump-forward failed"
	check_cursor 2 "jump-forward wide"
	$TMUX send-keys -X jump-forward é || fail "$mode: jump-forward failed"
	check_cursor 6 "jump-forward e acute"
	$TMUX send-keys -X jump-again || fail "$mode: jump-again failed"
	check_cursor 6 "jump-again with no more"
	$TMUX send-keys -X jump-backward 中 || fail "$mode: jump-backward failed"
	check_cursor 2 "jump-backward wide"
	$TMUX send-keys -X jump-to-forward é || fail "$mode: jump-to-forward failed"
	check_cursor 5 "jump-to-forward e acute"
	$TMUX send-keys -X jump-to-backward a || fail "$mode: jump-to-backward failed"
	check_cursor 1 "jump-to-backward a"
	$TMUX send-keys -X jump-forward z || fail "$mode: jump-forward z failed"
	check_cursor 1 "jump-forward not found"

	$TMUX kill-server 2>/dev/null
done

exit 0
