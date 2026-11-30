#!/bin/sh

# Keypad keys (application keypad sequences) are text at a prompt: KP1 KP2 are
# 1 2, KP/ KP- KP. are / - . and KPEnter accepts the prompt.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 cat || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
$TMUX command-prompt -b -p 'x' 'set -g @v "%%"' || exit 1
sleep 1
# ESC O o = KP/, ESC O q = KP1, ESC O r = KP2, ESC O m = KP-, ESC O n = KP.
# ESC O M = KPEnter.
$TMUX2 send-keys -l "$(printf '\033Oo\033Oq\033Or\033Om\033On')"
sleep 1
typed=$($TMUX2 capture-pane -p | tail -1)
$TMUX2 send-keys -l "$(printf '\033OM')"
sleep 1
value=$($TMUX show -gv @v)

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$typed" = "x /12-." ] || { echo "typed: $typed"; exit 1; }
[ "$value" = "/12-." ] || { echo "value: $value"; exit 1; }
exit 0
