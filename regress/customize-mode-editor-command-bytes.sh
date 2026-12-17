#!/bin/sh

# The editor of customize-mode sets the command of a key with the bytes of the text, also when
# they are not valid UTF-8 (here 0x80 and 0xe9), as in tmux 3.8: list-keys prints the byte as
# \200 or \351, and it does not print the replacement character U+FFFD.

. ./customize-mode-common.inc
. ./customize-mode-bytes.inc

# case_ LABEL BYTE OCT: the command has the byte BYTE (a printf format). OCT is how a command
# prints the byte.
case_()
{
	label=$1
	b=$(printf "$2")
	oct=$3

	start_client
	$TMUX bind-key -T t9 F9 display-message old || fail "$label: bind-key failed"
	$TMUX customize-mode -t cm:0 -N -F "$FORMAT" -f '#{==:#{key},F9}' ||
		fail "$label: customize-mode failed"
	wait_mode 1
	send M-+ G Right Down
	editor "display-message a${b}b"
	send e
	wait_text "display-message a${oct}b" $TMUX list-keys -T t9 -F '#{key_command}' F9 ||
		fail "$label: the editor did not set the command, got '$($TMUX list-keys -T t9 | cat -v)'"
	send q
	wait_mode 0
}

case_ 200 '\200' '\200'
case_ 351 '\351' '\351'
exit 0
