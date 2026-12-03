#!/bin/sh

# A line of a tiled pane that has tabs and wide characters is redrawn as a
# line, with the cells under a floating pane (made with new-pane) left alone,
# when characters are deleted or inserted in it: a tab cut by the floating
# pane is not drawn over it or left as it was.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
PROBE="$TEST_TMUX -f/dev/null -Ltest3"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$PROBE kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The cell of a floating pane has the border inside it in tmux 3.8 (b=1) and
# has not here (b=0): a probe pane tells which. float W H L T COMMAND makes a
# floating pane that is W by H at column L, row T inside its border.
$PROBE new -d -x80 -y24 'sleep 100' || exit 1
$PROBE new-pane -d -x 20 -y 10 -X 5 -Y 3 'sleep 100' || exit 1
b=0
[ "$($PROBE list-panes -F '#{pane_width}' | tail -n 1)" = 18 ] && b=1
$PROBE kill-server
float() {
	w=$1 h=$2 l=$3 t=$4
	shift 4
	$TMUX new-pane -d -x $((w + 2 * b)) -y $((h + 2 * b)) -X $((l - b)) -Y $((t - b)) "$@"
}

GO=$(mktemp -u)
trap "rm -f $GO" 0 1 15

# The tiled pane has two lines of "a", a tab, "b", a tab, "c", a tab and
# letters, and a line of wide characters. The floating pane (10x3 at column 8,
# row 1) covers the end of the first tab on the first lines. Then the tiled
# pane deletes two characters on line 1, inserts three on line 2 and deletes
# two on line 3.
$TMUX new -d -x40 -y10 -s main "printf 'a\tb\tc\tdefghijklmnopqrstuvwxyz\n'; printf 'a\tb\tc\tdefghijklmnopqrstuvwxyz\n'; printf '\344\270\255\344\270\255\344\270\255\344\270\255\344\270\255\344\270\255\344\270\255\344\270\255\n'; while [ ! -f $GO ]; do sleep 0.1; done; printf '\033[1;1H\033[2P\033[2;1H\033[3@\033[3;1H\033[2P'; sleep 100" || exit 1
$TMUX set -g status off || exit 1
float 10 3 8 1 'sleep 100' || fail "new-pane"
$TMUX select-pane -t 0
$TMUX2 new -d -x40 -y10 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
touch $GO
sleep 1

$TMUX2 capture-pane -p -t a | head -n 5 >$GO.out
cat >$GO.want <<'EOF'
      b┌──────────┐   defghijklmnopqrs
   tuvw│          │
      b│          │   defghijklmnopqrs
tuvwxyz│          │
中中中 └──────────┘
EOF
cmp -s $GO.out $GO.want || { cat $GO.out; rm -f $GO.out $GO.want; fail "the first lines are wrong"; }
rm -f $GO.out $GO.want

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
