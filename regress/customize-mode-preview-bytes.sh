#!/bin/sh

# The preview of an item in customize-mode (the box below the tree) shows the key of an
# array item, the value of an option, the value of a variable, the note and the command of a key
# binding with their bytes: a byte that is not valid UTF-8 (here 0x80 and 0xe9) reaches the
# terminal as it is, as in tmux 3.8, and it does not become the replacement character U+FFFD or
# the text %s-invalid-utf8. Capture the bytes that a real attached client gets (an outer server
# copies the pane output to a file).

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
# the text WANT in what the terminal got (as `cat -v` shows it, without the colour changes). The
# keys go to the item that has the bytes.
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
	$INNER send-keys -t t:0 q
	if ! grep -aqF -- "$want" "$DIR/got"; then
		start=$(printf '%s' "$want" | cut -c1-8)
		echo "$name: no '$want', got: $(grep -a -o "$start.\{0,30\}" "$DIR/got" | head -1)" >&2
		status=1
	fi
}

b1=$(printf '\200')
b2=$(printf '\351')
# v LABEL BYTE SHOWN: the items with a byte in them, and what the terminal gets of the byte.
v()
{
	$INNER set-option -su user-keys || exit 1
	$INNER set-option -s "user-keys[x$2y]" "v$2w" || exit 1
	$INNER set-option -g @u "u$2w" || exit 1
	$INNER set-environment -g E "e$2f" || exit 1
	$INNER unbind -a -T t9 2>/dev/null
	$INNER bind -T t9 -N "n$2y" F9 display-message c || exit 1
	$INNER set-option -g status-left "l$2" || exit 1
	$INNER set-option -t t status-left "s#{session_name}$2" || exit 1

	t "array-key-$1" '#{==:#{option_name},user-keys}' "array option, key x$3y." \
	    Right Down Right Down
	t "array-value-$1" '#{==:#{option_name},user-keys}' "Option value: v$3w" \
	    Right Down Right Down
	t "user-value-$1" '#{==:#{option_name},@u}' "Option value: u$3w" M-+ Down Down
	t "variable-$1" '#{==:#{environment_name},E}' "Variable value: e$3f" \
	    M-+ Down Down Down Down Down Down
	t "session-value-$1" '#{==:#{option_name},status-left}' "Option value: s#{session_name}$3" \
	    M-+ Down Down
	t "expands-$1" '#{==:#{option_name},status-left}' "This expands to: st$3" M-+ Down Down
	t "global-value-$1" '#{==:#{option_name},status-left}' "Global value: l$3" M-+ Down Down
	t "note-$1" '#{&&:#{is_key},#{==:#{key},F9}}' "n$3y." M-+ G
}
v ascii a a
v 200 "$b1" 'M-^@'
v 351 "$b2" 'M-i'
exit $status
