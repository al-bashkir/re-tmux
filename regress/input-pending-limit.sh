#!/bin/sh
# Fails on tmux 3.8 on purpose: capture-pane -P keeps at most input-buffer-size bytes.

# The input of an incomplete escape sequence is kept for capture-pane -P, up to
# input-buffer-size bytes. A reset of the pane drops it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -Ltest"
TMP=$(mktemp -d) || exit 1
trap '$TMUX kill-server 2>/dev/null; rm -rf $TMP' 0

fail() {
	echo "$*"
	exit 1
}

size() {
	$TMUX capture-pane -p -P | wc -c
}

# The size once the pane has written all and two reads agree.
stable() {
	i=0
	last=
	while [ $i -lt 100 ]; do
		now=$(size)
		[ -e $TMP/done ] && [ "$now" = "$last" ] && break
		last=$now
		sleep 0.2
		i=$((i + 1))
	done
	echo $now
}

stop_server $TMUX
$TMUX -f/dev/null new -d || fail "no session"
LIMIT=$($TMUX show -sv input-buffer-size)
[ -n "$LIMIT" ] || fail "no input-buffer-size"

# The sequence is four bytes of prefix and N bytes of text. capture-pane -p adds
# a newline.
for n in $((LIMIT - 5)) $((LIMIT - 4)) $((LIMIT - 3)) $((LIMIT + 4096)); do
	rm -f $TMP/done
	stop_server $TMUX
	$TMUX -f/dev/null new -d -x80 -y24 "stty raw -echo; printf '\033]2;';
	    head -c $n /dev/zero | tr '\0' a; : >$TMP/done; exec cat >/dev/null" ||
		fail "no session"
	want=$((n + 4))
	[ $want -gt $LIMIT ] && want=$LIMIT
	got=$(stable)
	[ "$got" -eq $((want + 1)) ] || fail "$n: $got bytes, not $((want + 1))"
done

$TMUX send-keys -R
got=$(size)
[ "$got" -le 1 ] || fail "after a reset: $got bytes"

exit 0
