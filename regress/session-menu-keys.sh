#!/bin/sh

# The default session menu (right click on the left of the status line) has
# the key r for Rename (n is the key of Next) and d for Detach.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 || exit 1
menu=$($TMUX list-keys -T root MouseDown3StatusLeft) || fail "no binding"

# The text of the binding is different in the versions (quotes, spaces).
echo "$menu" | grep -Eq "Rename'? '?r'? ?\{ ?command-prompt" || fail "no Rename r: $menu"
echo "$menu" | grep -Eq "Detach'? '?d'? ?\{ ?detach-client" || fail "no Detach d: $menu"
echo "$menu" | grep -Eq "Rename'? '?n'? ?\{" && fail "Rename is still n: $menu"

$TMUX kill-server 2>/dev/null
exit 0
