#!/bin/sh

# The items of a menu are laid out for the width of the client: a name that is
# too long is cut and ends with >, the key of an item is shown at the right
# edge, a dim item (a name that starts with -) shows no key, and an item whose
# name expands to nothing is left out.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"

cleanup()
{
	stop_server "$TMUX2"
	stop_server "$TMUX"
}
trap cleanup 0 1 15
stop_server "$TMUX2"
stop_server "$TMUX"

fail() { echo "$1"; exit 1; }

$TMUX new -d -x30 -y12 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x30 -y12 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
i=0
while [ -z "$($TMUX list-clients -F x 2>/dev/null)" ]; do
	i=$((i + 1))
	[ $i -lt 100 ] || fail "the client did not attach"
	sleep 0.05
done

want="┌─Title──────────────────────┐
│ Short                  (s) │
│ o long for the client> (l) │
│ Dim                        │
│ Last            (C-M-Left) │
│ Tiny            (C-M-Left) │
└────────────────────────────┘"

# A short name with a key, a name that is too long for the 30 columns, a dim
# item with a key, an item that expands to nothing, and two items with a key
# that is longer than a quarter of the width.
$TMUX display-menu -x0 -y0 -T Title \
    "Short" s "" \
    "A name that is far too long for the client" l "" \
    "-Dim" d "" \
    "#{?0,Hidden,}" h "" \
    "Last" C-M-Left "" \
    "Tiny" C-M-Left "" &
got=
i=0
while [ $i -lt 50 ]; do
	i=$((i + 1))
	got=$($TMUX2 capture-pane -p | head -7)
	[ "$got" = "$want" ] && break
	sleep 0.1
done
[ "$got" = "$want" ] || fail "the menu is not as wanted: $got"

$TMUX2 send-keys Escape
wait
exit 0
