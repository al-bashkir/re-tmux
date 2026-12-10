#!/bin/sh

# The prompts of customize-mode (the key of an array item, the value of an option, unset, reset)
# show the name and the key of the item with their bytes: a byte that is
# not valid UTF-8 (here 0x80 and 0xe9) is dropped by the prompt, as in tmux 3.8, and the prompt
# does not show the text %s-invalid-utf8 (a C format that %s of strftime turns into the time) or
# the replacement character U+FFFD. Capture the bytes that a real attached client gets (an outer
# server copies the pane output to a file).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -Ltest -f/dev/null"
OUTER="$TEST_TMUX -Ltest2 -f/dev/null"
DIR=$(mktemp -d) || exit 1

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# settle: wait until the size of the capture has not changed for 0.4 s (at
# most 10 s).
settle()
{
	last=-1
	same=0
	i=0
	while [ $same -lt 4 ] && [ $i -lt 100 ]; do
		size=$(wc -c <"$DIR/log")
		if [ "$size" = "$last" ]; then same=$((same + 1)); else same=0; fi
		last=$size
		i=$((i + 1))
		sleep 0.1
	done
}

stop_server $OUTER
stop_server $INNER
$INNER new-session -d -x 100 -y 40 -s t cat || exit 1
$INNER set-option -g status off || exit 1
: >"$DIR/log"
$OUTER new-session -d -x 100 -y 40 -s a \
    "while [ ! -e '$DIR/go' ]; do sleep 0.01; done; exec env TERM=xterm-256color $INNER -u attach-session -t t" || exit 1
$OUTER set-option -g status off || exit 1
$OUTER pipe-pane -o -t a "cat >>'$DIR/log'" || exit 1
touch "$DIR/go"
i=0
while [ -z "$($INNER list-clients -F '#{client_name}' 2>/dev/null)" ]; do
	i=$((i + 1))
	[ $i -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done

status=0

# t NAME FILTER WANT KEYS...: open customize-mode with the filter, press the keys, and look for
# the text WANT in what the terminal got (as `cat -v` shows it, without the colour changes). C-c
# closes the prompt that the keys opened.
t()
{
	name=$1
	filter=$2
	want=$3
	shift 3
	settle
	: >"$DIR/log"
	$INNER customize-mode -t t:0 -f "$filter" || fail "$name: customize-mode failed"
	settle
	for k in "$@"; do
		$INNER send-keys -t t:0 "$k"
		sleep 0.2
	done
	settle
	cat -v "$DIR/log" | sed -e 's/\^\[\[[0-9;]*m//g' -e 's/\^\[([A-Z]//g' >"$DIR/got"
	$INNER send-keys -t t:0 C-c
	sleep 0.2
	$INNER send-keys -t t:0 q
	if ! grep -aqF -- "$want" "$DIR/got"; then
		start=$(printf '%s' "$want" | cut -c1-3)
		echo "$name: no '$want', got: $(grep -a -o "$start.\{0,24\}" "$DIR/got" | head -1)" >&2
		status=1
	fi
}

b1=$(printf '\200')
b2=$(printf '\351')
# v LABEL BYTE SHOWN: the items with a byte in them, and what the prompt shows of the byte.
v()
{
	$INNER set-option -su user-keys || exit 1
	$INNER set-option -s "user-keys[x$2y]" "v$2w" || exit 1
	$INNER set-option -g "@n$2x" "u" || exit 1

	arr='#{==:#{option_name},user-keys}'
	t "array-key-$1" "$arr" "(user-keys[x$3y]$4" Right Down Right Down a
	t "array-value-$1" "$arr" "(user-keys[x$3y]$4" Right Down Right Down Enter
	t "array-unset-$1" "$arr" "Unset user-keys[x$3y]$5" Right Down Right Down u
	opt="#{==:#{option_name},@n$2x}"
	t "option-value-$1" "$opt" "(@n${3}x, for session t$4" M-+ Down Down Enter
	t "option-unset-$1" "$opt" "Unset @n${3}x$5" M-+ Down Down u
	t "option-reset-$1" "$opt" "Reset @n${3}x to default$5" M-+ Down Down d
}
# The text ") " or "? " at the end of a prompt: after a byte 0xe9 the screen does not draw it,
# as for the -p text of command-prompt (see prompt-text-bytes.sh).
v ascii a a ') ' '? '
v 200 "$b1" '' ') ' '? '
v 351 "$b2" '' '' ''
exit $status
