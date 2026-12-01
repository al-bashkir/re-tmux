#!/bin/sh

# resize-pane on a floating pane (tmux 3ea458b9dc): -L -R -U -D take the
# number as the value of the flag (-L 5), the value is 1 when it is omitted;
# -L and -U also move the top left corner so that the opposite edge stays; -x
# and -y set the size. A change that leaves the size out of range is an error
# with a message. A tiled pane behaves as before. The size of the cell differs
# between 3.7 and 3.8 (the border), so the script compares sizes with the
# size before.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX new-pane -d -x 30 -y 10 -X 20 -Y 6 'sleep 100' || fail "new-pane"

# geom PANE: width height left top
geom() { $TMUX list-panes -F "#{pane_id} #{pane_width} #{pane_height} #{pane_left} #{pane_top}" | grep "^$1 " | cut -d' ' -f2-; }

# chk PANE ARGS DW DH DL DT: the geometry changes by these amounts.
chk() {
	p=$1 a=$2
	set -- $3 $4 $5 $6
	before=$(geom $p)
	set -- $* $before
	$TMUX resize-pane -t $p $a || fail "resize-pane $a failed"
	after=$(geom $p)
	want=$(echo "$1 $2 $3 $4 $5 $6 $7 $8" | awk '{print $5+$1, $6+$2, $7+$3, $8+$4}')
	[ "$after" = "$want" ] || fail "resize-pane $a: '$before' became '$after', want '$want'"
}

chk %1 '-R' 1 0 0 0
chk %1 '-R 4' 4 0 0 0
chk %1 '-L 3' 3 0 -3 0
chk %1 '-L' 1 0 -1 0
chk %1 '-D 2' 0 2 0 0
chk %1 '-U 2' 0 2 0 -2
chk %1 '-U' 0 1 0 -1
chk %1 '-R 2 -D 3' 2 3 0 0
chk %1 '-L -2' -2 0 2 0
chk %1 '-U -1' 0 -1 0 1

# The sizes are checked.
for a in '-R 20000' '-L 20000' '-D 20000' '-U 20000' '-R -20000'; do
	before=$(geom %1)
	err=$($TMUX resize-pane -t %1 $a 2>&1) && fail "resize-pane $a: no error"
	case "$err" in
	*"adjustment change is too big or too small") ;;
	*) fail "resize-pane $a: error '$err'" ;;
	esac
	[ "$(geom %1)" = "$before" ] || fail "resize-pane $a changed the pane"
done
err=$($TMUX resize-pane -t %1 -R abc 2>&1) && fail "resize-pane -R abc: no error"
case "$err" in
"adjustment invalid") ;;
*) fail "resize-pane -R abc: error '$err'" ;;
esac

# -x and -y set the size: a step of 1 changes it by 1.
$TMUX resize-pane -t %1 -x 30 || fail "-x 30"
w=$(geom %1 | cut -d' ' -f1)
$TMUX resize-pane -t %1 -x 31 || fail "-x 31"
[ "$(geom %1 | cut -d' ' -f1)" = $((w + 1)) ] || fail "-x 31 did not add 1"
$TMUX resize-pane -t %1 -y 12 || fail "-y 12"
h=$(geom %1 | cut -d' ' -f2)
$TMUX resize-pane -t %1 -y 14 || fail "-y 14"
[ "$(geom %1 | cut -d' ' -f2)" = $((h + 2)) ] || fail "-y 14 did not add 2"
for a in '-x 0' '-y 0'; do
	err=$($TMUX resize-pane -t %1 $a 2>&1) && fail "resize-pane $a: no error"
	case "$err" in
	*"size is too big or too small") ;;
	*) fail "resize-pane $a: error '$err'" ;;
	esac
done

# A tiled pane in a split window.
$TMUX kill-pane -t %1
$TMUX splitw -h -d 'sleep 100' || exit 1
w0=$($TMUX display-message -p -t %0 '#{pane_width}')
$TMUX resize-pane -t %0 -R 5 || fail "tiled -R 5"
[ "$($TMUX display-message -p -t %0 '#{pane_width}')" = $((w0 + 5)) ] || fail "tiled -R 5: width"
$TMUX resize-pane -t %0 -L 2 || fail "tiled -L 2"
[ "$($TMUX display-message -p -t %0 '#{pane_width}')" = $((w0 + 3)) ] || fail "tiled -L 2: width"
$TMUX resize-pane -t %0 -L || fail "tiled -L"
[ "$($TMUX display-message -p -t %0 '#{pane_width}')" = $((w0 + 2)) ] || fail "tiled -L: width"

# The layout change is reported.
$TMUX set -g @n 0 || exit 1
$TMUX set-hook -g window-layout-changed 'set -g @n 1' || exit 1
$TMUX resize-pane -t %0 -R 1 || fail "tiled -R"
sleep 0.5
[ "$($TMUX show -gv @n)" = 1 ] || fail "window-layout-changed did not run"

$TMUX kill-server 2>/dev/null
exit 0
