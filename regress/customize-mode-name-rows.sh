#!/bin/sh

# customize-mode keeps the bytes of the name of a key table and of an environment variable, also
# when they are not valid UTF-8 (here 0x80 and 0xe9), as in tmux 3.8: the row of the table, the
# prompt that adds a key to the table (and the key that it adds), the row of the variable and the
# prompt of the variable use the name as it is. A byte that is not valid UTF-8 is dropped by the
# screen, and it does not become the text %s-invalid-utf8 (a C format that %s of strftime turns
# into the time) or the replacement character U+FFFD; the name is not another name.

. ./customize-mode-common.inc
. ./customize-mode-bytes.inc

# case_ LABEL BYTE: the names have the byte BYTE (a printf format).
case_()
{
	label=$1
	b=$(printf "$2")

	# The row of a key table, and the prompt that adds a key to it.
	start_client
	$TMUX bind-key -T "a${b}b" x display-message old || fail "$label: bind-key failed"
	$TMUX customize-mode -t cm:0 -N -F "$FORMAT" -f '#{==:#{key},x}' ||
		fail "$label: customize-mode failed"
	wait_mode 1
	screen_has "Key Table - ab" || fail "$label: no row 'Key Table - ab' in '$(capture | cat -v)'"
	send j j j j j j j Enter
	screen_has "New key in ab" ||
		fail "$label: no prompt 'New key in ab' in '$(capture | cat -v)'"
	send_literal 'y display-message new'
	send Enter
	wait_text "display-message new" $TMUX list-keys -T "a${b}b" -F '#{key_command}' y ||
		fail "$label: the key was not added to the table, got '$($TMUX list-keys | cat -v | grep -a ' y ')'"
	send q
	wait_mode 0

	# The row of a variable, and its prompt.
	start_client
	$TMUX set-environment -t cm "e${b}f" v1 || fail "$label: set-environment failed"
	$TMUX customize-mode -t cm:0 -F "$FORMAT" -f '#{==:#{environment_value},v1}' ||
		fail "$label: customize-mode failed"
	wait_mode 1
	send j j j j j j Right j
	screen_has "ef:" || fail "$label: no row 'ef:' in '$(capture | cat -v)'"
	send Enter
	screen_has "(ef, for session cm" ||
		fail "$label: no prompt '(ef, for session cm' in '$(capture | cat -v)'"
	send C-c
	send q
	wait_mode 0

	# The value of a variable, and the note of a key, in the text of a row.
	$TMUX set-environment -t cm E2 "w${b}z" || fail "$label: set-environment failed"
	$TMUX customize-mode -t cm:0 -F 'R #{environment_name}[#{environment_value}]' \
		-f '#{==:#{environment_name},E2}' || fail "$label: customize-mode failed"
	wait_mode 1
	send j j j j j j Right
	screen_has "R E2[wz]" || fail "$label: no row 'R E2[wz]' in '$(capture | cat -v)'"
	send q
	wait_mode 0
	$TMUX bind-key -T t9 -N "n${b}m" F9 display-message old || fail "$label: bind-key failed"
	$TMUX customize-mode -t cm:0 -N -F 'R #{key}[#{key_note}]' -f '#{==:#{key},F9}' ||
		fail "$label: customize-mode failed"
	wait_mode 1
	send M-+ G
	screen_has "R F9[nm]" || fail "$label: no row 'R F9[nm]' in '$(capture | cat -v)'"
	send q
	wait_mode 0
}

case_ 200 '\200'
case_ 351 '\351'
exit 0
