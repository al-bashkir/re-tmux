#!/bin/sh

# capture-pane -e writes the colour of the underline (SGR 58) with the other
# attributes: a 256 colour, an RGB colour, a colour that is removed with SGR 59,
# a colour with an attribute change after it, a colour change, and the reset
# of all with SGR 0.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
EXP=$(mktemp)
trap "rm -f $TMP $EXP; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; echo "want:"; od -c "$EXP"; echo "got:"; od -c "$TMP"; exit 1; }

# The pane prints six rows, then it sets the title DONE: when the title is DONE,
# the pane has parsed all its output.
$TMUX new -d -x40 -y8 "
	printf '\033[58:5:196mu256\033[m\n'
	printf '\033[58:2::10:20:30mrgb\033[m\n'
	printf '\033[58;5;33mx\033[59my\033[m\n'
	printf '\033[4;58:5:196mA\033[1mB\033[m\n'
	printf '\033[58:5:1mA\033[58:5:2mB\033[0mC\n'
	printf '\033[58;2;1;2;3mA\033[24mB\033[4mC\033[m\033]2;DONE\007'
	sleep 100" || exit 1
i=0
while [ "$($TMUX display -p '#{pane_title}')" != DONE ]; do
	i=$((i + 1))
	[ $i -lt 300 ] || fail "the pane did not finish"
	sleep 0.1
done

$TMUX capturep -pe -S0 -E5 >"$TMP"
{
	printf '\033[58;5;196mu256\033[0m\n'
	printf '\033[58;2;10;20;30mrgb\033[0m\n'
	printf '\033[58;5;33mx\033[0my\n'
	printf '\033[4m\033[58;5;196mA\033[1mB\033[0m\n'
	printf '\033[58;5;1mA\033[58;5;2mB\033[0mC\n'
	printf '\033[58;2;1;2;3mAB\033[4mC\033[0m\n'
} >"$EXP"
cmp -s "$EXP" "$TMP" || fail "capture-pane -pe gives other bytes"

exit 0
