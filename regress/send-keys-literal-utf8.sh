#!/bin/sh

# send-keys -l sends UTF-8 characters, and bytes that are not part of one, as they are.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)

TMP=$(mktemp)
TMUX="$TEST_TMUX -Lsend-keys-literal-utf8-$$ -f/dev/null"
trap 'rm -f $TMP' 0 1 15

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	exit 1
}

$TMUX kill-server 2>/dev/null
$TMUX new-session -d -x40 -y5 "cat > $TMP" || fail "new-session failed"
$TMUX send-keys -l "$(printf 'a\344\270\255\303\251')" ||
    fail "send-keys of characters failed"
$TMUX send-keys -l "$(printf 'x\377y\303z\342\200')" ||
    fail "send-keys of bad bytes failed"
$TMUX send-keys -l "$(printf 'e\360\237\231\202')" ||
    fail "send-keys of a 4 byte character failed"
$TMUX send-keys C-d C-d || fail "send-keys C-d failed"

n=0
while $TMUX has-session 2>/dev/null; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the pane did not exit"
	sleep 0.1
done

expected=$(printf 'a\344\270\255\303\251x\377y\303z\342\200e\360\237\231\202' | od -An -c)
actual=$(od -An -c <"$TMP")
[ "$actual" = "$expected" ] || fail "expected '$expected', got '$actual'"

exit 0
