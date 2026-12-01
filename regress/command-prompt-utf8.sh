#!/bin/sh

# The text typed in command-prompt is put in the template as it is: characters
# of more than one byte are not cut to one byte.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y10 cat || exit 1
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

want="a$(printf '\303\251\344\270\226')b"
for template in "set -g @r '%%'" "set -g @r '%%%'" "set -g @r \"%%\""; do
	$TMUX set -g @r none
	$TMUX command-prompt -b -p '>' -I "$want" "$template" || fail "command-prompt"
	sleep 0.5
	$TMUX2 send-keys Enter
	sleep 0.5
	got=$($TMUX show -gqv @r)
	[ "$got" = "$want" ] || fail "$template: '$got', want '$want'"
done

# Typed characters.
$TMUX set -g @r none
$TMUX command-prompt -b -p '>' "set -g @r '%%'" || fail "command-prompt"
sleep 0.5
$TMUX2 send-keys -l "$want"
$TMUX2 send-keys Enter
sleep 0.5
got=$($TMUX show -gqv @r)
[ "$got" = "$want" ] || fail "typed: '$got', want '$want'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
