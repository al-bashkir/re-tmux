#!/bin/sh

# customize-mode: the key d sets a key binding back to its default command,
# and a variable of the environment has no default to go back to.

. ./customize-mode-common.inc

test_reset_key()
{
	start_client

	orig=$($TMUX list-keys -T prefix -F '#{key_command}' c) ||
		fail "default c binding not found"
	$TMUX bind-key -T prefix c display-message changed ||
		fail "change c binding failed"

	open_customize '#{==:#{key},c}'
	repeat_key j 10
	send Right j d y
	settle
	after=$($TMUX list-keys -T prefix -F '#{key_command}' c) ||
		fail "reset c binding not found"
	assert_equals "$after" "$orig" "reset key binding"
	send q
	wait_mode 0
}

test_reset_environment()
{
	start_client

	$TMUX set-environment -t cm CM_RESET_ENV keep ||
		fail "set environment failed"
	open_customize '#{==:#{environment_name},CM_RESET_ENV}'
	repeat_key j 6
	send Right j d
	settle
	screen=$(capture)
	assert_not_contains "$screen" "Reset CM_RESET_ENV to default?" \
		"no prompt to reset a variable"
	send y
	settle
	assert_equals "$($TMUX show-environment -t cm CM_RESET_ENV)" \
		"CM_RESET_ENV=keep" "reset does not touch a variable"
	assert_alive "reset environment"
	send q
	wait_mode 0
}

cleanup_servers
test_reset_key
test_reset_environment
cleanup
exit 0
