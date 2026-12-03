#!/bin/sh

# select-layout with a preset (even-horizontal, even-vertical, main-*, tiled)
# arranges the tiled panes only: a floating pane stays floating and does not
# move or change size (tmux 824ef37f5f; before it the floating pane became a
# tiled one). The tiled panes fill the window. Checked with 3 tiled panes and
# with 2 (a different branch of the main-* layouts).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# floating: the geometry of the floating pane; tiled: "WxH" of the tiled panes, one per line.
floating() { $TMUX list-panes -F '#{pane_floating_flag} #{pane_width}x#{pane_height}@#{pane_left},#{pane_top}' | grep '^1'; }
tiled() { $TMUX list-panes -F '#{pane_floating_flag} #{pane_width} #{pane_height} #{pane_left} #{pane_top}' | grep '^0'; }

for n in 3 2; do
	$TMUX new -d -x80 -y24 -s s$n 'sleep 100' || exit 1
	i=1
	while [ $i -lt $n ]; do
		$TMUX split-window -d -t s$n 'sleep 100' || fail "split-window"
		i=$((i + 1))
	done
	$TMUX new-pane -d -t s$n -x 20 -y 6 -X 10 -Y 4 'sleep 100' || fail "new-pane"
	want=$(floating)
	[ -n "$want" ] || fail "n=$n: no floating pane"

	for l in even-horizontal even-vertical main-horizontal main-vertical main-horizontal-mirrored \
	    main-vertical-mirrored tiled; do
		$TMUX select-layout -t s$n $l || fail "n=$n $l: select-layout"
		got=$(floating)
		[ "$got" = "$want" ] || fail "n=$n $l: floating pane '$got' (was '$want')"
		[ "$(tiled | wc -l)" -eq "$n" ] || fail "n=$n $l: $(tiled | wc -l) tiled panes"
		# The tiled panes cover the window: the area of each plus a column or row of border.
		area=$(tiled | awk '{ a += ($2 + 1) * ($3 + 1) } END { print a }')
		[ "$area" -ge $((80 * 24)) ] || fail "n=$n $l: the tiled panes cover only $area cells"
	done
	# A preset changes the arrangement of the tiled panes.
	$TMUX select-layout -t s$n even-horizontal || exit 1
	[ "$(tiled | awk '{ print $2 }' | sort -u | wc -l)" -le 2 ] || fail "n=$n even-horizontal: widths differ"
	[ "$(tiled | awk '{ print $3 }' | sort -u)" = 24 ] || fail "n=$n even-horizontal: not as high as the window"
	$TMUX select-layout -t s$n even-vertical || exit 1
	[ "$(tiled | awk '{ print $2 }' | sort -u)" = 80 ] || fail "n=$n even-vertical: not as wide as the window"
	$TMUX kill-session -t s$n
done

$TMUX kill-server 2>/dev/null
exit 0
