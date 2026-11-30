#!/bin/sh

# REP (CSI b) repeats the last character in the character set that is active
# when REP is received, so a repeated ACS character is drawn as ACS too.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x20 -y5 "printf '\\033(0q\\033[3b'; sleep 5" || exit 1
sleep 1
# With -e, ACS cells are written between SO and SI.
out=$($TMUX capturep -pe|head -1)
$TMUX kill-server 2>/dev/null
[ "$out" = "$(printf '\016qqqq\017')" ] || { echo "got: $out"; exit 1; }
exit 0
