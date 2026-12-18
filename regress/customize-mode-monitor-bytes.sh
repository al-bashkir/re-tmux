#!/bin/sh

# The format variable option_monitor of customize-mode keeps the bytes of the monitor of a hook,
# also when they are not valid UTF-8 (here 0x80 and 0xe9), as in tmux 3.8: a byte is dropped by the
# screen, and it does not become the replacement character U+FFFD.

. ./customize-mode-common.inc
. ./customize-mode-bytes.inc

# case_ LABEL BYTE: the monitor has the byte BYTE (a printf format).
case_()
{
	label=$1
	b=$(printf "$2")

	start_client
	$TMUX set-hook -g -B "@mon::a${b}b" 'display-message mon' || fail "$label: set-hook failed"
	$TMUX customize-mode -t cm:0 -N -F 'R #{option_name}[#{option_monitor}]' \
		-f '#{m:@mon*,#{option_name}}' || fail "$label: customize-mode failed"
	wait_mode 1
	send M-+ Down Down
	screen_has "R @mon[@mon::ab]" ||
		fail "$label: no row 'R @mon[@mon::ab]' in '$(capture | cat -v)'"
	send q
	wait_mode 0
}

case_ 200 '\200'
case_ 351 '\351'
exit 0
