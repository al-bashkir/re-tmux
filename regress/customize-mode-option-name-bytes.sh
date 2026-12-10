#!/bin/sh

# customize-mode finds a user option by the bytes of its name, also when they are not valid UTF-8
# (here 0x80 and 0xe9), as in tmux 3.8: the preview of the option and the editor of its value use
# the name as it is. The name is not turned into another name (the replacement character U+FFFD
# in place of each byte), so the option is found.

. ./customize-mode-common.inc
. ./customize-mode-bytes.inc

# case_ LABEL BYTE CAT OCT: the name has the byte BYTE (a printf format). CAT is what `cat -v`
# prints of the byte, and OCT is how show-options prints it in a value.
case_()
{
	label=$1
	b=$(printf "$2")
	cat=$3
	oct=$4

	start_client
	$TMUX set-option -g "@n${b}x" old || fail "$label: set-option failed"
	$TMUX customize-mode -t cm:0 -F "$FORMAT" -f "#{==:#{option_name},@n${b}x}" ||
		fail "$label: customize-mode failed"
	wait_mode 1
	send M-+ Down Down
	screen_has "Option value: old" ||
		fail "$label: no preview 'Option value: old' in '$(capture | cat -v)'"
	editor "new${b}v"
	send e
	wait_text "@n${cat}x new${oct}v" $TMUX show-options -g "@n${b}x" ||
		fail "$label: the editor did not set the option, got '$($TMUX show-options -g | cat -v | grep -a '^@n')'"
	send q
	wait_mode 0
}

case_ 200 '\200' 'M-^@' '\200'
case_ 351 '\351' 'M-i' '\351'
exit 0
