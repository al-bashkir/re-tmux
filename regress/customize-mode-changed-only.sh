#!/bin/sh

# customize-mode: the key C shows only the items that differ from their
# default (the trees with nothing left disappear, the environment trees go),
# a user option that is a hook event is listed with the hooks, and the
# previews give the repeat flag of a key as "Repeat: on|off".

. ./customize-mode-common.inc

test_changed_only()
{
	start_client

	$TMUX set-option -s @cm_changed yes ||
		fail "set changed server option failed"
	$TMUX bind-key -T prefix User1 display-message changed-only ||
		fail "set changed key failed"

	open_customize
	screen=$(capture)
	assert_contains "$screen" "Global Environment" \
		"all items show the environment"
	send C
	settle
	send M-+
	settle
	screen=$(capture)
	assert_contains "$screen" "@cm_changed" "changed-only user option"
	assert_contains "$screen" "User1" "changed-only key"
	assert_not_contains "$screen" "Global Environment" \
		"changed-only hides environment"
	assert_not_contains "$screen" "Window & Pane Hooks" \
		"changed-only hides a tree with no changed item"
	send C
	settle
	send M--
	settle
	screen=$(capture)
	assert_contains "$screen" "Global Environment" \
		"second C shows the environment again"
	send q
	wait_mode 0
}

test_changed_only_default_key()
{
	start_client

	# A key with its default binding is not a change.
	open_customize '#{==:#{key},c}'
	send C
	settle
	send M-+ End
	settle
	screen=$(capture)
	assert_not_contains "$screen" "CM K c=" \
		"default key c is hidden by changed-only"
	send C
	settle
	send M-+ End Up Right j
	settle
	screen=$(capture)
	assert_contains "$screen" "Command: new-window" \
		"default key c is shown again"
	send q
	wait_mode 0

	$TMUX bind-key -T prefix c display-message changed ||
		fail "change c binding failed"
	open_customize '#{==:#{key},c}'
	send C
	settle
	send M-+ End Right j
	settle
	screen=$(capture)
	assert_contains "$screen" "Command: display-message changed" \
		"changed key c is shown by changed-only"
	assert_contains "$screen" "The default is: new-window" \
		"changed key c shows its default"
	send q
	wait_mode 0
}

test_user_hook_listed()
{
	start_client

	$TMUX set-hook -g @cm_hook 'display-message hook' ||
		fail "set user hook failed"
	$TMUX set-option -s @cm_plain plain ||
		fail "set user option failed"

	open_customize '#{==:#{option_name},@cm_hook}'
	repeat_key j 3
	send Right j
	settle
	screen=$(capture)
	assert_contains "$screen" "This hook doesn't have a description." \
		"user hook description"
	assert_contains "$screen" "This is a user hook." "user hook kind"
	assert_contains "$screen" "Hook command: display-message hook" \
		"user hook value"
	send q
	wait_mode 0

	open_customize '#{==:#{option_name},@cm_plain}'
	send Right j
	settle
	screen=$(capture)
	assert_contains "$screen" "This option doesn't have a description." \
		"user option description"
	assert_contains "$screen" "Option value: plain" "user option value"
	send q
	wait_mode 0
}

test_key_repeat_line()
{
	start_client

	$TMUX bind-key -r -T prefix User1 display-message repeat ||
		fail "set repeat key failed"
	open_customize '#{==:#{key},User1}'
	repeat_key j 10
	send Right j
	settle
	screen=$(capture)
	assert_contains "$screen" "Repeat: on" "repeat line of a key"
	assert_contains "$screen" "Command: display-message repeat" \
		"command line of a key"
	send q
	wait_mode 0
}

cleanup_servers
test_changed_only
test_changed_only_default_key
test_user_hook_listed
test_key_repeat_line
cleanup
exit 0
