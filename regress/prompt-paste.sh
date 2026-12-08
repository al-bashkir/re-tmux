#!/bin/sh

# C-y in a command prompt puts the top paste buffer at the cursor, but only
# the text up to the first control character or the first byte that is not
# valid UTF-8 (a character that is cut short is not used either), and after
# C-w it puts the text that was cut. With no paste buffer nothing happens.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

$TMUX new-session -d -s s -x 80 -y 24 cat || fail "new-session failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
$TMUX set -g @r unset || fail "set @r failed"

# prompt KEYS...: open a command prompt that stores its text in @r, type the
# keys, press Enter, and wait (at most 5 s) until @r has the text WANT (the
# first argument).
prompt()
{
	want=$1
	shift
	$TMUX set -g @r unset || fail "set @r failed"
	$TMUX command-prompt -b "set -g @r '%%'" || fail "command-prompt failed"
	for k in "$@"; do
		case $k in
		-l=*) $TMUX2 send-keys -l "${k#-l=}" || fail "send-keys -l failed" ;;
		*) $TMUX2 send-keys "$k" || fail "send-keys $k failed" ;;
		esac
	done
	$TMUX2 send-keys Enter || fail "send-keys Enter failed"
	n=0
	while [ "$($TMUX show -gv @r)" != "$want" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "keys $*: the prompt gave '$($TMUX show -gv @r)', want '$want'"
		sleep 0.1
	done
}

# paste DATA WANT: the paste buffer is DATA; C-y at the end of an empty
# prompt gives WANT.
paste()
{
	$TMUX set-buffer "$1" || fail "set-buffer failed"
	prompt "$2" C-y
}

paste "plain" "plain"
paste "$(printf 'ab\tcd')" "ab"
paste "$(printf 'a\303\251\344\270\226b')" "$(printf 'a\303\251\344\270\226b')"
paste "$(printf 'ab\200cd')" "ab"
paste "$(printf 'ab\351cd')" "ab"
paste "$(printf 'ab\303')" "ab"
paste "$(printf 'ab\303(cd')" "ab"
paste "$(printf '\177')" ""
paste "$(printf '\001ab')" ""
paste "$(printf 'one\ntwo')" "one"
long=$(printf '%0200d' 0 | tr 0 x)
paste "$long" "$long"

# At the cursor, not at the end.
$TMUX set-buffer "xy" || fail "set-buffer failed"
prompt "AxyB" -l=AB Left C-y

# The text that was cut with C-w is put back, not the paste buffer; C-k cuts to
# the end of the line but does not keep the text for C-y.
$TMUX set-buffer "buffer" || fail "set-buffer failed"
prompt "foo bar" -l="foo bar" C-w C-y
prompt "foo bar" -l="foo bar" C-w C-y
prompt "foo barbar" -l="foo bar" C-w C-y C-y
prompt "ab" -l="abcd" Left Left C-k
prompt "abbufferbuffer" -l="abcd" Left Left C-k C-y C-y

# With no paste buffer nothing is put.
for b in $($TMUX list-buffers -F '#{buffer_name}'); do
	$TMUX delete-buffer -b "$b" || fail "delete-buffer failed"
done
prompt "ab" -l=ab C-y

exit 0
