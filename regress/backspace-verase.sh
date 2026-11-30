#!/bin/sh

# A client terminal whose erase character (termios VERASE) is C-h: the byte
# 0x08 it sends must be the BSpace key, not C-h.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null
TMUX2="$TEST_TMUX -Ltest2"
$TMUX2 kill-server 2>/dev/null

TMP=$(mktemp)
trap "rm -f $TMP" 0 1 15

$TMUX2 -f/dev/null new -d || exit 1
$TMUX -f/dev/null new -d "stty erase ^H; $TMUX2 attach" || exit 1
sleep 1

$TMUX2 command-prompt -k 'display-message -pl "%%"' >"$TMP" &
sleep 0.05
$TMUX send-keys 0x08
wait

got=$(tr -d '[:space:]' <"$TMP")
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$got" = "BSpace" ] || { echo "0x08 with VERASE ^H -> '$got'"; exit 1; }
exit 0
