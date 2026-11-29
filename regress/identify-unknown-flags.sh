#!/bin/sh

# A client from a newer tmux sends client flag bits this server does not
# know. The server must ignore them and keep running.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

# Needs a system tmux 3.6 or later (new CLIENT_* bits, same protocol).
OTHER=$(command -v tmux) || exit 0
case "$($OTHER -V)" in
"tmux 3."[6-9]*|"tmux next-"*) ;;
*) exit 0 ;;
esac

$TMUX -f/dev/null new -d || exit 1
SOCK=$($TMUX display -p '#{socket_path}') || exit 1
$OTHER -S "$SOCK" ls >/dev/null 2>&1
sleep 1
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
