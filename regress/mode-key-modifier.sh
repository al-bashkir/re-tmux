#!/bin/sh

# The keys of the modes are compared as a whole key code: a key with a
# modifier (M-x is x with the meta bit, C-x is x with the control bit) is not
# the plain letter. In choose-tree, choose-buffer, choose-client and
# customize-mode M-x, C-x, M-d, M-p and M-C do nothing; the plain letters act.

. ./customize-mode-common.inc

screen_has()
{
	capture | grep -F -q "$1"
}

test_choose_tree()
{
	start_client
	$TMUX new-window -d -t cm cat || fail "new-window failed"
	$TMUX choose-tree -w -t cm:0 || fail "choose-tree failed"
	wait_mode 1
	settle

	send M-x
	settle
	screen_has "Kill window" && fail "choose-tree: M-x asked to kill a window"
	send C-x
	settle
	screen_has "Kill window" && fail "choose-tree: C-x asked to kill a window"
	assert_equals "$($TMUX list-windows -t cm | wc -l | tr -d ' ')" 2 \
		"choose-tree: windows after M-x and C-x"
	send x
	settle
	screen_has "Kill window" || fail "choose-tree: x did not ask to kill"
	assert_alive "choose-tree"
}

test_choose_buffer()
{
	start_client
	$TMUX set-buffer -b b1 one || fail "set-buffer failed"
	$TMUX set-buffer -b b2 two || fail "set-buffer failed"
	$TMUX choose-buffer -t cm:0 || fail "choose-buffer failed"
	wait_mode 1
	settle

	send M-d
	send C-d
	send M-p
	settle
	assert_equals "$($TMUX list-buffers | wc -l | tr -d ' ')" 2 \
		"choose-buffer: buffers after M-d and C-d"
	assert_equals "$($TMUX display-message -p -t cm:0 '#{pane_in_mode}')" 1 \
		"choose-buffer: mode after M-p"
	send d
	settle
	assert_equals "$($TMUX list-buffers | wc -l | tr -d ' ')" 1 \
		"choose-buffer: buffers after d"
	assert_alive "choose-buffer"
}

pick_client()
{
	$TMUX choose-client -t cm:0 "set-option -s @picked '%%'" ||
		fail "choose-client failed"
	wait_mode 1
	settle
	for k in "$@"; do
		send "$k"
	done
	send Enter
	wait_mode 0
	$TMUX show-options -sv @picked
}

test_choose_client()
{
	start_client
	OUT2="$TEST_TMUX -LtestC$$ -f/dev/null"
	$OUT2 new-session -d -s out2 -x 80 -y 24 "$TMUX attach -t cm" ||
		fail "second outer client failed"
	wait_clients 2

	# A modified key does not detach a client and does not move the
	# selection (the plain key moves it to the next client).
	first=$(pick_client)
	assert_equals "$(pick_client M-d M-x M-z)" "$first" \
		"choose-client: client picked after M-d, M-x and M-z"
	assert_equals "$($TMUX list-clients -F x | wc -l | tr -d ' ')" 2 \
		"choose-client: clients after M-d, M-x and M-z"
	$TMUX choose-client -t cm:0 || fail "choose-client failed"
	wait_mode 1
	settle
	send d
	wait_clients 1
	assert_alive "choose-client"
	$OUT2 kill-server 2>/dev/null
}

test_customize()
{
	start_client
	$TMUX set-option -s @cm_changed yes || fail "set-option failed"
	open_customize
	assert_contains "$(capture)" "Global Environment" "customize: all items"

	send M-C
	settle
	assert_contains "$(capture)" "Global Environment" \
		"customize: M-C shows only the changed items"
	send C
	settle
	assert_not_contains "$(capture)" "Global Environment" \
		"customize: C hides the unchanged items"
	assert_alive "customize"
}

cleanup_servers
test_choose_tree
test_choose_buffer
test_choose_client
test_customize
cleanup
exit 0
