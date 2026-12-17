#!/bin/sh

# The note of a key, the value of a user option and the name of a user option
# are drawn by customize-mode with their bytes: a byte that is not valid UTF-8
# is dropped by the screen, as in tmux 3.8, and it does not become the
# replacement character U+FFFD or the text %s-invalid-utf8. Capture the bytes
# that a real attached client gets (an outer server copies the pane output to a
# file).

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

# t NAME LETTER WANT KEYS...: open customize-mode with the filter, press the
# keys, and compare the text that is drawn with LETTER, x, WANT, y. Escape
# closes the mode.
FILTER=
t()
{
	name=$1
	letter=$2
	want=$3
	shift 3
	settle
	: >"$DIR/log"
	$INNER customize-mode -t t:0 -N -f "$FILTER" || fail "$name: customize-mode failed"
	settle
	for k in "$@"; do
		$INNER send-keys -t t:0 "$k"
		sleep 0.2
	done
	settle
	got=$(cat -v "$DIR/log" | tr '\n' '|' | grep -a -o "${letter}x[^xy|]\{0,9\}y" | head -1)
	$INNER send-keys -t t:0 q
	if [ "$got" != "${letter}x${want}y" ]; then
		echo "$name: drew '$got', want '${letter}x${want}y'" >&2
		status=1
	fi
}
status=0

# The note of the key F9 in the table t9 is the line after Command.
note()
{
	$INNER unbind -a -T t9 2>/dev/null
	$INNER bind -T t9 -N "n$1" F9 display-message c || exit 1
	FILTER='#{&&:#{is_key},#{==:#{key},F9}}'
}
# A user option with a value that has the bytes.
value()
{
	$INNER set-option -g @u "u$1" || exit 1
	FILTER='#{==:#{option_name},@u}'
}
# A user option with a name that has the bytes.
uname()
{
	$INNER set-option -g "@n$1" v || exit 1
	FILTER="#{==:#{option_name},@n$1}"
}

b1=$(printf 'x\200y')
b2=$(printf 'x\351y')
# v LABEL BYTES WANT: the three places, with BAD = BYTES.
v()
{
	note "$2"
	t "note-$1" n "$3" M-+ G Right
	value "$2"
	t "value-$1" u "$3" M-+
	uname "$2"
	t "name-$1" n "$3" M-+
}
v ascii xay a
v 200 "$b1" ''
v 351 "$b2" ''
exit $status
