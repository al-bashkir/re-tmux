#!/bin/sh

# The reply to OSC 52 ? names the clipboard that the pane asked for: a query
# for c gets an answer for c, a query with no name gets none.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }

# The pane asks for clipboard $1 and keeps what it gets, in hex.
ask() {
	: >"$OUT"
	$TMUX respawn-pane -k "stty raw -echo; printf '\033]52;$1;?\033\\\\'; cat >$OUT" || exit 1
	sleep 1.5
	tr -d '\0' <"$OUT" | od -An -c | tr -d ' \n'
}

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g set-clipboard on || exit 1
$TMUX set-buffer innerdata || exit 1

# base64 of "innerdata" is aW5uZXJkYXRh
got=$(ask c)
case "$got" in
*'033]52;c;aW5uZXJkYXRh'*) ;;
*) fail "query for c: '$got'" ;;
esac

got=$(ask)
case "$got" in
*'033]52;;aW5uZXJkYXRh'*) ;;
*) fail "query without name: '$got'" ;;
esac

exit 0
