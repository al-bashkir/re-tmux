#!/bin/sh

# A NUL byte in the output of a pane is logged by the server (-vv) as
# "input_c0_dispatch: '" followed by the NUL. The message is a C string, so the
# log line ends before the NUL, as in tmux 3.8, and the server does not exit.
# retmux may add the source location at the end of the line only.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; rm -rf "$DIR"; exit 1; }

# The server of the tested tmux writes its log in the current directory.
cd "$DIR" || exit 1
$TMUX -vv new -d -x40 -y5 "printf 'a\\000b\\n'; sleep 100" || fail "new"
n=0
while ! $TMUX capture-pane -p 2>/dev/null | grep -q 'a.*b'; do
	n=$((n + 1))
	$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
	[ $n -gt 100 ] && fail "no output of the pane"
	sleep 0.1
done
$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"

awk '
	$2 == "input_c0_dispatch:" && $3 == "'"'"'" &&
	    (NF == 3 || (NF == 4 && $4 ~ /^\[.*\]$/)) { ok = 1 }
	END { exit !ok }
' "$DIR"/tmux-server-*.log || fail "no \"input_c0_dispatch: '\" line: $(grep -a input_c0_dispatch "$DIR"/tmux-server-*.log | head -3 | od -c | head -3)"

$TMUX kill-server 2>/dev/null
rm -rf "$DIR"
exit 0
