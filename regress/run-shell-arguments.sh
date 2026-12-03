#!/bin/sh

# The arguments after the shell command of run-shell are the formats #{1},
# #{2} and so on in the command.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

out=$($TMUX run-shell 'echo "#{1}-#{2}-#{3}|#{session_name}"' one two) || fail "run-shell"
want='one-two-|0'
[ "$out" = "$want" ] || fail "output is '$out', not '$want'"

# An argument is text, not a format: it is expanded once.
out=$($TMUX run-shell 'echo "#{1}"' '#{session_name}') || fail "run-shell"
want='#{session_name}'
[ "$out" = "$want" ] || fail "output is '$out', not '$want'"

$TMUX kill-server 2>/dev/null
exit 0
