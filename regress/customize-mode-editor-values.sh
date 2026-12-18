#!/bin/sh

# customize-mode: the value that the editor gives is not used when it is not
# right. A number that is not a number, commands that do not parse, an empty
# file and an editor that fails change nothing and the mode goes on. The value
# of an item of an array option is set, and the value of the array option
# itself makes a new item.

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

wait_file()
{
	# usage: wait_file <path>
	i=0
	while [ "$i" -lt 50 ]; do
		[ -e "$1" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	fail "the editor did not run: no $1"
}

# An editor that writes the file $TMP/value (when it exists) and then says that
# it has run, with $TMP/done. $TMP/status is its exit status.
make_editor()
{
	editor="$TMP/editor.sh"
	{
		echo '#!/bin/sh'
		printf 'if [ -e "%s/value" ]; then cat "%s/value" > "$1"; fi\n' \
			"$TMP" "$TMP"
		printf 'if [ -e "%s/empty" ]; then : > "$1"; fi\n' "$TMP"
		printf 'touch "%s/done"\n' "$TMP"
		printf 'exit "$(cat "%s/status")"\n' "$TMP"
	} > "$editor" || fail "write editor helper failed"
	chmod +x "$editor" || fail "chmod editor helper failed"
	$TMUX set-option -g editor "$editor" || fail "set editor failed"
	echo 0 > "$TMP/status"
}

# Run the editor once with a value: the key e is sent, and the call returns
# when the editor has run and the mode has had time to use the value.
edit_with()
{
	rm -f "$TMP/done"
	send e
	wait_file "$TMP/done"
	settle
	settle
}

test_editor_values()
{
	start_client
	make_editor

	# A number: a value that is not a number changes nothing.
	$TMUX set-option -s escape-time 77 || fail "set escape-time failed"
	open_customize '#{==:#{option_name},escape-time}'
	send Right j
	printf 'abc' > "$TMP/value"
	edit_with
	assert_equals "$($TMUX show-option -sv escape-time)" 77 \
		"a value that is not a number"
	assert_alive "bad number"
	printf '88' > "$TMP/value"
	edit_with
	assert_equals "$($TMUX show-option -sv escape-time)" 88 \
		"a number"

	# An empty file and an editor that fails change nothing.
	rm -f "$TMP/value"
	: > "$TMP/empty"
	edit_with
	assert_equals "$($TMUX show-option -sv escape-time)" 88 \
		"an empty file"
	rm -f "$TMP/empty"
	printf '99' > "$TMP/value"
	echo 1 > "$TMP/status"
	edit_with
	assert_equals "$($TMUX show-option -sv escape-time)" 88 \
		"an editor that fails"
	echo 0 > "$TMP/status"
	assert_alive "empty and failed edit"
	send q
	wait_mode 0

	# Commands that do not parse leave the binding as it is.
	$TMUX bind-key -T prefix User3 display-message old ||
		fail "set key failed"
	open_customize '#{==:#{key},User3}'
	repeat_key j 10
	send Right j Right j
	printf 'no-such-command' > "$TMP/value"
	edit_with
	assert_equals \
		"$($TMUX list-keys -T prefix -F '#{key_command}' User3)" \
		"display-message old" "commands that do not parse"
	printf 'display-message new' > "$TMP/value"
	edit_with
	assert_equals \
		"$($TMUX list-keys -T prefix -F '#{key_command}' User3)" \
		"display-message new" "commands that parse"
	assert_alive "bad commands"
	send q
	wait_mode 0
}

test_editor_array()
{
	start_client
	make_editor

	$TMUX set-option -s 'user-keys[3]' three || fail "set user-keys failed"
	open_customize '#{==:#{option_name},user-keys}'
	# Server Options, the option and its item.
	send Right j Right j
	printf 'edited' > "$TMP/value"
	edit_with
	assert_equals "$($TMUX show-option -s user-keys | tr '\n' '|')" \
		'user-keys[3] edited|' "the item of an array option"

	# The array option itself: the value is a new item, with the first key
	# that is not used.
	send k
	printf 'second' > "$TMP/value"
	edit_with
	assert_equals "$($TMUX show-option -s user-keys | tr '\n' '|')" \
		'user-keys[0] second|user-keys[3] edited|' \
		"the array option as a whole"
	assert_alive "array"
	send q
	wait_mode 0
}

cleanup_servers
test_editor_values
test_editor_array
cleanup
exit 0
