#!/bin/sh

# customize-mode: Enter on the title of a tree adds a new item (a user option
# or hook, an environment variable, a key binding), and the actions still work
# when the item has gone (or a prompt is answered after it has gone).

. ./customize-mode-common.inc

test_user_option()
{
	start_client

	open_customize
	send Enter
	settle
	send_literal "cm_add added"
	send Enter
	settle
	assert_equals "$($TMUX show-options -sqv @cm_add)" "added" \
		"added server user option"

	send q
	wait_mode 0
	open_customize '#{==:#{option_name},@cm_add}'
	send Right j Enter
	settle
	replace_prompt "changed"
	assert_equals "$($TMUX show-options -sqv @cm_add)" "changed" \
		"set user option"

	send u y
	settle
	assert_empty "$($TMUX show-options -sqv @cm_add)" "unset user option"
	send q
	wait_mode 0
}

test_reset_window_pane_option()
{
	start_client

	$TMUX set-option -g window-style fg=red ||
		fail "set global window-style failed"
	$TMUX set-window-option -t cm:0 window-style fg=green ||
		fail "set window window-style failed"
	$TMUX set-option -p -t cm:0.0 window-style fg=blue ||
		fail "set pane window-style failed"

	open_customize '#{==:#{option_name},window-style}'
	send j j Right j
	settle
	send d y
	settle

	assert_equals "$($TMUX show-option -gqv window-style)" "default" \
		"reset global window-style"
	assert_empty "$($TMUX show-options -wqv -t cm:0 window-style)" \
		"reset window window-style"
	assert_empty "$($TMUX show-option -p -t cm:0.0 -qv window-style)" \
		"reset pane window-style"
	send q
	wait_mode 0
}

test_environment()
{
	start_client

	open_customize
	repeat_key j 6
	send Enter
	settle
	send_literal "CM_ENV=one"
	send Enter
	settle
	assert_equals "$($TMUX show-environment -t cm CM_ENV)" \
		"CM_ENV=one" "add session environment"

	send q
	wait_mode 0
	open_customize '#{==:#{environment_name},CM_ENV}'
	repeat_key j 6
	send Right j Enter
	settle
	replace_prompt "two"
	assert_equals "$($TMUX show-environment -t cm CM_ENV)" \
		"CM_ENV=two" "set session environment"

	send S
	settle
	replace_prompt "global"
	assert_equals "$($TMUX show-environment -g CM_ENV)" \
		"CM_ENV=global" "set global environment"

	send u y
	settle
	$TMUX show-environment -t cm CM_ENV >/dev/null 2>&1 &&
		fail "unset session environment: variable still exists"
	send q
	wait_mode 0
}

test_user_hook()
{
	start_client

	open_customize
	repeat_key j 3
	send Enter
	settle
	send_literal "cm_hook display-message hook"
	send Enter
	settle
	assert_equals "$($TMUX show-option -qv @cm_hook)" \
		"display-message hook" "add user hook"
	$TMUX set-hook -E @cm_hook || fail "fire user hook failed"

	send q
	wait_mode 0
	open_customize '#{==:#{option_name},@cm_hook}'
	repeat_key j 3
	send Right j
	settle
	screen=$(capture)
	assert_contains "$screen" "@cm_hook" "user hook shown as hook"
	assert_contains "$screen" "This is a user hook." "user hook text"

	send u y
	settle
	assert_empty "$($TMUX show-option -qv @cm_hook)" "unset user hook"
	send q
	wait_mode 0
}

test_tagged_unset()
{
	start_client

	$TMUX set-option -s @cm_tag_a one || fail "set tag option a failed"
	$TMUX set-option -s @cm_tag_b two || fail "set tag option b failed"

	open_customize '#{m/r:^@cm_tag_,#{option_name}}'
	send Right j t j t U y
	settle
	assert_empty "$($TMUX show-options -sqv @cm_tag_a)" \
		"tagged unset option a"
	assert_empty "$($TMUX show-options -sqv @cm_tag_b)" \
		"tagged unset option b"
	send q
	wait_mode 0
}

test_key_binding()
{
	start_client

	open_customize
	repeat_key j 10
	send Enter
	settle
	send_literal "User0 display-message before"
	send Enter
	settle
	keys=$($TMUX list-keys -T prefix User0 2>/dev/null) ||
		fail "added key binding not found"
	assert_contains "$keys" "display-message before" "add key binding"

	send q
	wait_mode 0
	open_customize '#{==:#{key},User0}'
	repeat_key j 10
	send Right j Right j
	settle

	send s
	settle
	replace_prompt "display-message after"
	keys=$($TMUX list-keys -T prefix User0 2>/dev/null) ||
		fail "edited key binding not found"
	assert_contains "$keys" "display-message after" "set key command"

	send j s
	settle
	replace_prompt "custom note"
	note=$($TMUX list-keys -T prefix -F '#{key_note}' User0)
	assert_equals "$note" "custom note" "set key note"

	send j s
	settle
	keys=$($TMUX list-keys -T prefix User0 2>/dev/null) ||
		fail "repeat key binding not found"
	assert_contains "$keys" "bind-key -r" "toggle key repeat"

	send u y
	settle
	$TMUX list-keys -T prefix User0 >/dev/null 2>&1 &&
		fail "unset key binding: binding still exists"
	send q
	wait_mode 0
}

test_stale_current_items()
{
	start_client

	$TMUX set-option -s @cm_stale_option old ||
		fail "set stale option failed"
	open_customize '#{==:#{option_name},@cm_stale_option}'
	send Right j
	settle
	$TMUX set-option -su @cm_stale_option ||
		fail "external unset stale option failed"
	send Enter
	send u y
	send d y
	settle
	assert_alive "stale option current item"
	send q
	wait_mode 0

	$TMUX set-environment -t cm CM_STALE_ENV old ||
		fail "set stale environment failed"
	open_customize '#{==:#{environment_name},CM_STALE_ENV}'
	repeat_key j 6
	send Right j
	settle
	$TMUX set-environment -t cm -u CM_STALE_ENV ||
		fail "external unset stale environment failed"
	send Enter
	send S
	send u y
	settle
	assert_alive "stale environment current item"
	send q
	wait_mode 0

	$TMUX bind-key -T prefix User3 display-message stale ||
		fail "set stale key failed"
	open_customize '#{==:#{key},User3}'
	repeat_key j 10
	send Right j
	settle
	$TMUX unbind-key -T prefix User3 ||
		fail "external unbind stale key failed"
	send s
	send d y
	send u y
	settle
	assert_alive "stale key current item"
	send q
	wait_mode 0
}

test_prompt_invalidation()
{
	start_client

	$TMUX set-option -s @cm_prompt_stale old ||
		fail "set prompt stale option failed"
	open_customize '#{==:#{option_name},@cm_prompt_stale}'
	send Right j Enter
	settle
	$TMUX set-option -su @cm_prompt_stale ||
		fail "external unset prompt option failed"
	replace_prompt "new"
	assert_empty "$($TMUX show-options -sqv @cm_prompt_stale)" \
		"prompt stale option should not be recreated"
	assert_alive "stale option prompt"
	send q
	wait_mode 0

	$TMUX bind-key -T prefix User4 display-message old ||
		fail "set prompt stale key failed"
	open_customize '#{==:#{key},User4}'
	repeat_key j 10
	send Right j Right j s
	settle
	$TMUX unbind-key -T prefix User4 ||
		fail "external unbind prompt key failed"
	replace_prompt "display-message new"
	$TMUX list-keys -T prefix User4 >/dev/null 2>&1 &&
		fail "prompt stale key should stay unbound"
	assert_alive "stale key prompt"
	send q
	wait_mode 0
}

test_invalid_prompts()
{
	start_client

	open_customize
	send Enter
	settle
	send C-u
	send_literal "bad value"
	send Enter
	settle
	assert_empty "$($TMUX show-options -sqv bad)" "invalid user option name"
	assert_contains "$(capture)" "User option name must start with @" \
		"invalid user option name message"
	assert_alive "invalid user option prompt"
	send Enter
	settle
	send_literal "only_name"
	send Enter
	settle
	assert_contains "$(capture)" "User option must be @name value" \
		"user option without a value message"
	send q
	wait_mode 0

	open_customize
	repeat_key j 10
	send Enter
	settle
	send_literal "NoSuchKey display-message invalid"
	send Enter
	settle
	assert_contains "$(capture)" "Unknown key: NoSuchKey" \
		"unknown key message"
	assert_alive "invalid key prompt"
	send Enter
	settle
	send_literal "User0"
	send Enter
	settle
	assert_contains "$(capture)" "Key binding must be key command" \
		"key without a command message"
	send q
	wait_mode 0

	open_customize
	repeat_key j 6
	send Enter
	settle
	send_literal "NOVALUE"
	send Enter
	settle
	assert_contains "$(capture)" "Environment variable must be NAME=value" \
		"environment without a value message"
	send Enter
	settle
	send_literal "-a=b"
	send Enter
	settle
	assert_contains "$(capture)" "Bad environment variable: -a=b" \
		"environment removal with a value message"
	send q
	wait_mode 0

	$TMUX bind-key -T prefix User6 display-message valid ||
		fail "set invalid command key failed"
	open_customize '#{==:#{key},User6}'
	repeat_key j 10
	send Right j Right j s
	settle
	replace_prompt "not-a-command -Z"
	keys=$($TMUX list-keys -T prefix -F '#{key_command}' User6)
	assert_equals "$keys" "display-message valid" \
		"invalid key command keeps old command"
	assert_alive "invalid key command prompt"
	send q
	wait_mode 0
}

cleanup_servers
test_user_option
test_reset_window_pane_option
test_environment
test_user_hook
test_tagged_unset
test_key_binding
test_stale_current_items
test_prompt_invalidation
test_invalid_prompts
cleanup
exit 0
