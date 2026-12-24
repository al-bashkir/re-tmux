#!/bin/sh

# Fails on tmux 3.8 on purpose: select-layout -E spreads cells with tiled panes
# resize-pane -L, -R, -U and -D grow a pane and shrink its neighbours, and
# stop when a neighbour has one cell left; a number far past the neighbours
# gives the same result as the largest one that fits. select-layout -E
# (spread) gives the cells of the parent of the target pane the same size
# again. The window has four panes in two columns. After each command the script prints the checksum of
# #{window_layout} (cksum) and the ID, size and position of each pane. The
# expected lines are the output of the tmux that has 67d1c4dc (select-layout -E
# also counts a cell that has tiled panes in it).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

# step LABEL COMMAND...: run the command, then print its status, the layout
# checksum and the panes
step() {
	l=$1; shift
	$TMUX "$@" >/dev/null
	rc=$?
	c=$($TMUX display-message -p '#{window_layout}' | cksum | cut -d' ' -f1)
	p=$($TMUX list-panes -F '#{pane_id}:#{pane_width}x#{pane_height}@#{pane_left},#{pane_top}' | paste -sd' ')
	echo "$l rc=$rc $c $p"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX split-window -d -h 'sleep 100' || exit 1
$TMUX split-window -d -v -t0 'sleep 100' || exit 1
$TMUX split-window -d -v -t2 'sleep 100' || exit 1
$TMUX select-pane -t 0 || exit 1

got=$(
	step initial list-panes
	for d in R L D U; do
		for n in 3 100; do
			step "t0 -$d $n" resize-pane -t0 -$d $n
		done
	done
	for d in R L D U; do
		for n in 5 100; do
			step "t3 -$d $n" resize-pane -t3 -$d $n
		done
	done
	step "-E" select-layout -E
	step "-E t0" select-layout -E -t0
	step "-E t1" select-layout -E -t1
	step "-E t2" select-layout -E -t2
	step "t1 -L 100" resize-pane -t1 -L 100
	step "-E t1" select-layout -E -t1
	step "t3 -U 100" resize-pane -t3 -U 100
	step "-E t3" select-layout -E -t3
)

want=$(cat <<'EOF'
initial rc=0 360547879 %0:40x12@0,0 %2:40x11@0,13 %1:39x12@41,0 %3:39x11@41,13
t0 -R 3 rc=0 4246112231 %0:43x12@0,0 %2:43x11@0,13 %1:36x12@44,0 %3:36x11@44,13
t0 -R 100 rc=0 3415063411 %0:78x12@0,0 %2:78x11@0,13 %1:1x12@79,0 %3:1x11@79,13
t0 -L 3 rc=0 2564033939 %0:75x12@0,0 %2:75x11@0,13 %1:4x12@76,0 %3:4x11@76,13
t0 -L 100 rc=0 4272904755 %0:1x12@0,0 %2:1x11@0,13 %1:78x12@2,0 %3:78x11@2,13
t0 -D 3 rc=0 3835407751 %0:1x15@0,0 %2:1x8@0,16 %1:78x12@2,0 %3:78x11@2,13
t0 -D 100 rc=0 4232968779 %0:1x22@0,0 %2:1x1@0,23 %1:78x12@2,0 %3:78x11@2,13
t0 -U 3 rc=0 4183048440 %0:1x19@0,0 %2:1x4@0,20 %1:78x12@2,0 %3:78x11@2,13
t0 -U 100 rc=0 1558632606 %0:1x1@0,0 %2:1x22@0,2 %1:78x12@2,0 %3:78x11@2,13
t3 -R 5 rc=0 2809954896 %0:6x1@0,0 %2:6x22@0,2 %1:73x12@7,0 %3:73x11@7,13
t3 -R 100 rc=0 1693221408 %0:78x1@0,0 %2:78x22@0,2 %1:1x12@79,0 %3:1x11@79,13
t3 -L 5 rc=0 4002997788 %0:73x1@0,0 %2:73x22@0,2 %1:6x12@74,0 %3:6x11@74,13
t3 -L 100 rc=0 1558632606 %0:1x1@0,0 %2:1x22@0,2 %1:78x12@2,0 %3:78x11@2,13
t3 -D 5 rc=0 3444236855 %0:1x1@0,0 %2:1x22@0,2 %1:78x17@2,0 %3:78x6@2,18
t3 -D 100 rc=0 2072662681 %0:1x1@0,0 %2:1x22@0,2 %1:78x22@2,0 %3:78x1@2,23
t3 -U 5 rc=0 3444236855 %0:1x1@0,0 %2:1x22@0,2 %1:78x17@2,0 %3:78x6@2,18
t3 -U 100 rc=0 1732073530 %0:1x1@0,0 %2:1x22@0,2 %1:78x1@2,0 %3:78x22@2,2
-E rc=0 4072668928 %0:1x12@0,0 %2:1x11@0,13 %1:78x1@2,0 %3:78x22@2,2
-E t0 rc=0 1435878418 %0:40x12@0,0 %2:40x11@0,13 %1:39x1@41,0 %3:39x22@41,2
-E t1 rc=0 1435878418 %0:40x12@0,0 %2:40x11@0,13 %1:39x1@41,0 %3:39x22@41,2
-E t2 rc=0 360547879 %0:40x12@0,0 %2:40x11@0,13 %1:39x12@41,0 %3:39x11@41,13
t1 -L 100 rc=0 4272904755 %0:1x12@0,0 %2:1x11@0,13 %1:78x12@2,0 %3:78x11@2,13
-E t1 rc=0 360547879 %0:40x12@0,0 %2:40x11@0,13 %1:39x12@41,0 %3:39x11@41,13
t3 -U 100 rc=0 1435878418 %0:40x12@0,0 %2:40x11@0,13 %1:39x1@41,0 %3:39x22@41,2
-E t3 rc=0 360547879 %0:40x12@0,0 %2:40x11@0,13 %1:39x12@41,0 %3:39x11@41,13
EOF
)

$TMUX kill-server 2>/dev/null
if [ "$got" != "$want" ]; then
	echo "got:"
	echo "$got"
	echo "wanted:"
	echo "$want"
	exit 1
fi
exit 0
