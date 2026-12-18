#!/bin/sh

# A prompt of customize-mode that starts with the key or the value of an item keeps the bytes
# of it, also when they are not valid UTF-8 (here 0x80 and 0xe9), as in tmux 3.8: the input
# that is accepted as it is changes nothing, and a new key for an item of an array option moves
# the value with its bytes. The bytes are not replaced by U+FFFD or by the text %s-invalid-utf8.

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

stop_server $OUTER
stop_server $INNER
$INNER new-session -d -x 100 -y 40 -s t cat || exit 1
$INNER set-option -g status off || exit 1
$OUTER new-session -d -x 100 -y 40 -s a \
    "exec env TERM=xterm-256color $INNER -u attach-session -t t" || exit 1
$OUTER set-option -g status off || exit 1
i=0
while [ -z "$($INNER list-clients -F '#{client_name}' 2>/dev/null)" ]; do
	i=$((i + 1))
	[ $i -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done

status=0

# t NAME FILTER KEYS...: open customize-mode with the filter and press the keys. The mode ends
# when the keys have been handled (q closes it, also with no prompt left).
t()
{
	name=$1
	filter=$2
	shift 2
	$INNER customize-mode -t t:0 -f "$filter" || fail "$name: customize-mode failed"
	sleep 0.5
	for k in "$@"; do
		$INNER send-keys -t t:0 "$k"
		sleep 0.2
	done
	sleep 0.5
	$INNER send-keys -t t:0 q
	sleep 0.2
}

# check NAME WANT COMMAND...: the output of the command is WANT (printf format).
check()
{
	name=$1
	want=$2
	shift 2
	printf "$want" >"$DIR/want"
	"$@" >"$DIR/got" 2>&1
	if ! cmp -s "$DIR/want" "$DIR/got"; then
		echo "$name: got '$(od -c <"$DIR/got" | head -3 | tr -s ' ')' want '$(od -c <"$DIR/want" | head -3 | tr -s ' ')'" >&2
		status=1
	fi
}

arr='#{==:#{option_name},user-keys}'
# v LABEL BYTE SHOWN: with an item of an array option, a user option and a variable that have
# the byte. SHOWN is the byte in the value as show-options and show-environment give it.
v()
{
	label=$1
	b=$2
	$INNER set-option -su user-keys || exit 1
	$INNER set-option -s "user-keys[x${b}y]" "v${b}w" || exit 1
	$INNER set-option -g @u "u${b}w" || exit 1
	$INNER set-environment -g E "e${b}f" || exit 1

	# The input as it is.
	t "array-key-$label" "$arr" Right Down Right Down a Enter
	check "array-key-$label" "user-keys[x${b}y] v$3w\n" $INNER show-options -s user-keys
	t "array-value-$label" "$arr" Right Down Right Down Enter Enter
	check "array-value-$label" "user-keys[x${b}y] v$3w\n" $INNER show-options -s user-keys
	t "option-value-$label" '#{==:#{option_name},@u}' M-+ Down Down Enter Enter
	check "option-value-$label" "@u u$3w\n" $INNER show-options -g @u
	t "variable-value-$label" '#{==:#{environment_name},E}' M-+ Down Down Down Down Down Down Enter Enter
	check "variable-value-$label" "E=e${b}f\n" $INNER show-environment -g E

	# A new key: the value moves with its bytes.
	t "array-newkey-$label" "$arr" Right Down Right Down a C-u k Enter
	check "array-newkey-$label" "user-keys[k] v$3w\n" $INNER show-options -s user-keys
}
v ascii a a
v 200 "$(printf '\200')" '\\200'
v 351 "$(printf '\351')" '\\351'
exit $status
