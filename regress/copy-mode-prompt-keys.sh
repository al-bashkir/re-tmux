#!/bin/sh

# M-C-Up and M-C-Down are bound to previous-prompt and next-prompt in the
# emacs copy mode table (tmux b29f5688bd).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 || exit 1
keys=$($TMUX list-keys -T copy-mode) || fail "list-keys"
echo "$keys" | grep -q '^bind-key  -T copy-mode C-M-Up  *send-keys -X previous-prompt$' ||
	fail "no C-M-Up binding"
echo "$keys" | grep -q '^bind-key  -T copy-mode C-M-Down  *send-keys -X next-prompt$' ||
	fail "no C-M-Down binding"
$TMUX list-keys -T copy-mode-vi | grep -q 'C-M-Up' && fail "C-M-Up in the vi table"

$TMUX kill-server 2>/dev/null
exit 0
