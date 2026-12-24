#!/bin/sh
# Fails on tmux 3.8 on purpose: its server does not greet a new client

# The server sends MSG_HELLO (13) to each new client before anything else.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
case $TEST_TMUX in
/*) ;;
*) TEST_TMUX=$PWD/$TEST_TMUX ;;
esac
TMP=$(mktemp -d /tmp/tmux-regress.XXXXXX) || exit 1
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
. ./regress-common.inc
trap 'stop_server $TMUX; rm -rf "$TMP"' EXIT

$TMUX new-session -d 'exec cat' || exit 1
cd "$TMP" || exit 1
$TMUX -vv list-sessions >/dev/null || exit 1
first=$(grep -E 'peer .* message ' tmux-client-*.log | head -1)
printf '%s\n' "$first" | grep -qE 'message (13$|Ok\(MSG_HELLO\))' || {
	echo "the first message of the server is not MSG_HELLO: $first" >&2
	exit 1
}

exit 0
