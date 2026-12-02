#!/bin/sh

# customize-mode: the key e opens the value of the current item in the editor
# (an option, the command or the note of a key, an environment variable); the
# value is set when the editor exits. Nothing is set when the item is gone by
# then, and a flag or a choice option and a tree line have no editor.

. ./customize-mode-common.inc

wait_value()
{
	# usage: wait_value <expected> <command...>
	want=$1
	shift
	i=0
	while [ "$i" -lt 50 ]; do
		value=$("$@" 2>/dev/null)
		[ "$value" = "$want" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	return 1
}

test_editor()
{
	start_client

	editor="$TMP/editor.sh"
	editor_value="$TMP/editor-value"
	{
		echo '#!/bin/sh'
		printf 'cat "%s" > "$1"\n' "$editor_value"
	} > "$editor" || fail "write editor helper failed"
	chmod +x "$editor" || fail "chmod editor helper failed"

	$TMUX set-option -g editor "$editor" || fail "set editor failed"
	$TMUX set-option -g @cm_edit old || fail "set edit option failed"

	printf 'edited' > "$editor_value" || fail "write editor value failed"
	open_customize '#{==:#{option_name},@cm_edit}'
	send j Right j e
	wait_value edited $TMUX show-option -gqv @cm_edit ||
		fail "edit option in editor: got '$value'"
	send q
	wait_mode 0

	$TMUX bind-key -T prefix User2 display-message old ||
		fail "set editor key failed"
	printf 'display-message edited' > "$editor_value" ||
		fail "write editor key command failed"
	open_customize '#{==:#{key},User2}'
	repeat_key j 10
	send Right j Right j e
	wait_value "display-message edited" \
		$TMUX list-keys -T prefix -F '#{key_command}' User2 ||
		fail "edit key command in editor: got '$value'"

	printf 'edited note' > "$editor_value" ||
		fail "write editor key note failed"
	send j e
	wait_value "edited note" \
		$TMUX list-keys -T prefix -F '#{key_note}' User2 ||
		fail "edit key note in editor: got '$value'"
	send q
	wait_mode 0

	$TMUX set-environment -t cm CM_EDIT_ENV old ||
		fail "set editor environment failed"
	printf 'env-edited' > "$editor_value" ||
		fail "write editor environment failed"
	open_customize '#{==:#{environment_name},CM_EDIT_ENV}'
	repeat_key j 6
	send Right j e
	wait_value "CM_EDIT_ENV=env-edited" \
		$TMUX show-environment -t cm CM_EDIT_ENV ||
		fail "edit environment in editor: got '$value'"
	send q
	wait_mode 0
}

test_editor_waiting()
{
	start_client

	editor="$TMP/waiting-editor.sh"
	{
		echo '#!/bin/sh'
		echo 'sleep 3'
		echo 'printf edited > "$1"'
	} > "$editor" || fail "write waiting editor helper failed"
	chmod +x "$editor" || fail "chmod waiting editor helper failed"
	$TMUX set-option -g editor "$editor" || fail "set waiting editor failed"

	$TMUX set-option -g @cm_wait old || fail "set waiting option failed"
	open_customize '#{==:#{option_name},@cm_wait}'
	send j Right j e
	settle
	panes=$($TMUX list-panes -F '#{pane_floating_flag}' | tr -d '\n')
	assert_equals "$panes" "01" "the editor runs in a floating pane"
	# The mode takes no key but the ones that end it.
	$TMUX send-keys -t %0 j Enter || fail "send-keys to the mode failed"
	settle
	assert_equals "$($TMUX show-option -gqv @cm_wait)" "old" \
		"the value is kept while the editor runs"
	$TMUX resize-pane -t %1 -x 20 -y 5 || fail "resize-pane"
	$TMUX move-pane -t %1 -P bottom-right || fail "move-pane"
	settle
	screen=$(capture)
	echo "$screen" | grep -q 'WAITING FOR EDITOR (PID [0-9]*)' ||
		fail "no waiting message in '$screen'"
	wait_value edited $TMUX show-option -gqv @cm_wait ||
		fail "the editor did not set the option: got '$value'"
	assert_alive "waiting editor"
	send q
	wait_mode 0
}

test_editor_waiting_clear()
{
	start_client

	editor="$TMP/clear-editor.sh"
	{
		echo '#!/bin/sh'
		echo 'sleep 3'
	} > "$editor" || fail "write clear editor helper failed"
	chmod +x "$editor" || fail "chmod clear editor helper failed"
	$TMUX set-option -g editor "$editor" || fail "set clear editor failed"

	# Fill the tree so that text lies under the waiting message.
	i=0
	while [ "$i" -lt 30 ]; do
		$TMUX set-option -g "@cm_fill_$i" x || fail "set fill option failed"
		i=$((i + 1))
	done
	fill=ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ
	$TMUX customize-mode -t cm:0 -F "$fill" \
		-f '#{m:@cm_fill_*,#{option_name}}' || fail "customize-mode failed"
	wait_mode 1
	settle
	send j Right j e
	settle
	panes=$($TMUX list-panes -F '#{pane_floating_flag}' | tr -d '\n')
	assert_equals "$panes" "01" "the editor runs in a floating pane"
	$TMUX resize-pane -t %1 -x 20 -y 5 || fail "resize-pane"
	$TMUX move-pane -t %1 -P bottom-right || fail "move-pane"
	settle
	screen=$(capture)
	# The cells inside the box next to the text are blank, not the tree.
	echo "$screen" | grep -q ' WAITING FOR EDITOR (PID [0-9]*) ' ||
		fail "the waiting message does not clear its box in '$screen'"
	send q
	wait_mode 0
}

test_editor_not_editable()
{
	start_client

	editor="$TMP/never-editor.sh"
	{
		echo '#!/bin/sh'
		printf 'touch "%s/ran"\n' "$TMP"
	} > "$editor" || fail "write never editor helper failed"
	chmod +x "$editor" || fail "chmod never editor helper failed"
	$TMUX set-option -g editor "$editor" || fail "set never editor failed"

	# A flag, a choice and a title line have no value to edit.
	open_customize '#{==:#{option_name},status}'
	send e
	settle
	send j Right j e
	settle
	send q
	wait_mode 0
	open_customize '#{==:#{option_name},clear-on-attach}'
	send Right j e
	settle
	send q
	wait_mode 0
	[ ! -e "$TMP/ran" ] || fail "an editor ran for an item without a value"
	assert_equals "$($TMUX list-panes -F x | wc -l | tr -d ' ')" "1" \
		"no floating pane for an item without a value"
}

test_editor_invalidation()
{
	start_client

	editor="$TMP/slow-editor.sh"
	{
		echo '#!/bin/sh'
		echo 'sleep 1'
		echo 'printf edited > "$1"'
	} > "$editor" || fail "write slow editor helper failed"
	chmod +x "$editor" || fail "chmod slow editor helper failed"
	$TMUX set-option -g editor "$editor" || fail "set slow editor failed"

	$TMUX set-option -g @cm_editor_stale old ||
		fail "set editor stale option failed"
	open_customize '#{==:#{option_name},@cm_editor_stale}'
	send j Right j e
	settle
	$TMUX set-option -gu @cm_editor_stale ||
		fail "external unset editor option failed"
	sleep 2
	assert_empty "$($TMUX show-option -gqv @cm_editor_stale)" \
		"editor stale option should not be recreated"
	assert_alive "stale option editor"
	send q
	wait_mode 0

	$TMUX bind-key -T prefix User5 display-message old ||
		fail "set editor stale key failed"
	open_customize '#{==:#{key},User5}'
	repeat_key j 10
	send Right j Right j e
	settle
	$TMUX unbind-key -T prefix User5 ||
		fail "external unbind editor key failed"
	sleep 2
	$TMUX list-keys -T prefix User5 >/dev/null 2>&1 &&
		fail "editor stale key should stay unbound"
	assert_alive "stale key editor"
	send q
	wait_mode 0

	$TMUX set-environment -t cm CM_EDITOR_STALE old ||
		fail "set editor stale environment failed"
	open_customize '#{==:#{environment_name},CM_EDITOR_STALE}'
	repeat_key j 6
	send Right j e
	settle
	$TMUX set-environment -t cm -u CM_EDITOR_STALE ||
		fail "external unset editor environment failed"
	sleep 2
	assert_equals "$($TMUX show-environment -t cm CM_EDITOR_STALE)" \
		"CM_EDITOR_STALE=edited" "editor stale environment is reset"
	assert_alive "stale environment editor"
	send q
	wait_mode 0
}

cleanup_servers
test_editor
test_editor_waiting
test_editor_waiting_clear
test_editor_not_editable
test_editor_invalidation
cleanup
exit 0
