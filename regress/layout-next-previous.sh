#!/bin/sh

# next-layout and previous-layout step through the layout sets one at a time.
# With four panes in a window of 80x24, six next-layout commands and then six
# previous-layout commands give the layouts below. The first previous-layout
# goes back to the layout of the fifth next-layout. The expected strings are
# the output of tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check $got $wanted $what
check() { [ "$1" = "$2" ] || fail "$3: got $1 (wanted $2)"; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1

next1='{"V":2,"L":{"t":"h","w":80,"h":24,"x":0,"y":0,"c":[{"t":"p","w":20,"h":24,"x":0,"y":0,"a":true,"i":0,"I":"%0"},{"t":"p","w":19,"h":24,"x":21,"y":0,"i":1,"I":"%3"},{"t":"p","w":19,"h":24,"x":41,"y":0,"i":2,"I":"%2"},{"t":"p","w":19,"h":24,"x":61,"y":0,"i":3,"I":"%1"}]}}'
next2='{"V":2,"L":{"t":"v","w":80,"h":24,"x":0,"y":0,"c":[{"t":"p","w":80,"h":6,"x":0,"y":0,"a":true,"i":0,"I":"%0"},{"t":"p","w":80,"h":5,"x":0,"y":7,"i":1,"I":"%3"},{"t":"p","w":80,"h":5,"x":0,"y":13,"i":2,"I":"%2"},{"t":"p","w":80,"h":5,"x":0,"y":19,"i":3,"I":"%1"}]}}'
next3='{"V":2,"L":{"t":"v","w":80,"h":24,"x":0,"y":0,"c":[{"t":"p","w":80,"h":22,"x":0,"y":0,"a":true,"i":0,"I":"%0"},{"t":"h","w":80,"h":1,"x":0,"y":23,"c":[{"t":"p","w":26,"h":1,"x":0,"y":23,"i":1,"I":"%3"},{"t":"p","w":26,"h":1,"x":27,"y":23,"i":2,"I":"%2"},{"t":"p","w":26,"h":1,"x":54,"y":23,"i":3,"I":"%1"}]}]}}'
next4='{"V":2,"L":{"t":"v","w":80,"h":24,"x":0,"y":0,"c":[{"t":"h","w":80,"h":1,"x":0,"y":0,"c":[{"t":"p","w":26,"h":1,"x":0,"y":0,"i":1,"I":"%3"},{"t":"p","w":26,"h":1,"x":27,"y":0,"i":2,"I":"%2"},{"t":"p","w":26,"h":1,"x":54,"y":0,"i":3,"I":"%1"}]},{"t":"p","w":80,"h":22,"x":0,"y":2,"a":true,"i":0,"I":"%0"}]}}'
next5='{"V":2,"L":{"t":"h","w":80,"h":24,"x":0,"y":0,"c":[{"t":"p","w":78,"h":24,"x":0,"y":0,"a":true,"i":0,"I":"%0"},{"t":"v","w":1,"h":24,"x":79,"y":0,"c":[{"t":"p","w":1,"h":8,"x":79,"y":0,"i":1,"I":"%3"},{"t":"p","w":1,"h":7,"x":79,"y":9,"i":2,"I":"%2"},{"t":"p","w":1,"h":7,"x":79,"y":17,"i":3,"I":"%1"}]}]}}'
next6='{"V":2,"L":{"t":"h","w":80,"h":24,"x":0,"y":0,"c":[{"t":"v","w":1,"h":24,"x":0,"y":0,"c":[{"t":"p","w":1,"h":8,"x":0,"y":0,"i":1,"I":"%3"},{"t":"p","w":1,"h":7,"x":0,"y":9,"i":2,"I":"%2"},{"t":"p","w":1,"h":7,"x":0,"y":17,"i":3,"I":"%1"}]},{"t":"p","w":78,"h":24,"x":2,"y":0,"a":true,"i":0,"I":"%0"}]}}'
prev6='{"V":2,"L":{"t":"v","w":80,"h":24,"x":0,"y":0,"c":[{"t":"h","w":80,"h":11,"x":0,"y":0,"c":[{"t":"p","w":39,"h":11,"x":0,"y":0,"a":true,"i":0,"I":"%0"},{"t":"p","w":40,"h":11,"x":40,"y":0,"i":1,"I":"%3"}]},{"t":"h","w":80,"h":12,"x":0,"y":12,"c":[{"t":"p","w":39,"h":12,"x":0,"y":12,"i":2,"I":"%2"},{"t":"p","w":40,"h":12,"x":40,"y":12,"i":3,"I":"%1"}]}]}}'

n=0
for want in "$next1" "$next2" "$next3" "$next4" "$next5" "$next6"; do
	n=$((n + 1))
	$TMUX next-layout || exit 1
	check "$($TMUX display-message -p '#{window_layout}')" "$want" "next-layout $n"
done

n=0
for want in "$next5" "$next4" "$next3" "$next2" "$next1" "$prev6"; do
	n=$((n + 1))
	$TMUX previous-layout || exit 1
	check "$($TMUX display-message -p '#{window_layout}')" "$want" "previous-layout $n"
done

$TMUX kill-server 2>/dev/null
exit 0
