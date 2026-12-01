#!/bin/sh

# The prefix keys { } M-{ M-} move a floating pane to a corner (tmux 19393e13db
# and 56779f9542: they were swap-pane -U / -D before). /usr/bin/tmux 3.8 has
# swap-pane on { } again (af35bcb64f), so this script passes only on a build
# that is between those commits.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1

keys=$($TMUX list-keys -T prefix)
for want in \
	'\\{ .*move-pane -P top-left' \
	'\\} .*move-pane -P top-right' \
	'"M-{" .*move-pane -P bottom-left' \
	'"M-}" .*move-pane -P bottom-right'; do
	echo "$keys" | grep -q -- "$want" || fail "no binding: $want"
done
echo "$keys" | grep -q 'swap-pane -[UD]$' && fail "swap-pane -U/-D still bound"
[ "$($TMUX list-keys -N -T prefix | grep -c 'Move pane to')" = 4 ] || fail "notes"

$TMUX kill-server 2>/dev/null
exit 0
