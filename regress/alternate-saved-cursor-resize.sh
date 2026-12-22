#!/bin/sh

# The cursor that the alternate screen saves (CSI ? 1049 h) can be below the
# pane when it comes back (CSI ? 1049 l): the pane became lower, then its width
# changed, while CSI ? 47 l and h changed the screen. The cursor is then moved
# into the pane, and the server goes on.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

DIR=$(mktemp -d)
trap '$TMUX kill-server 2>/dev/null; exec 3>&-; rm -f $DIR/*; rmdir $DIR' 0 1 15
mkfifo $DIR/in || exit 1
exec 3<>$DIR/in

# Print $1 in the pane and wait until the pane has read it (a new title).
print()
{
	i=$((i + 1))
	printf "$1\033]2;step$i\007" >&3
	n=0
	while [ "$($TMUX display-message -p -t%0 '#{pane_title}' 2>&1)" != step$i ]; do
		n=$((n + 1))
		[ $n -lt 100 ] || { echo "$2: no answer after step $i"; exit 1; }
		sleep 0.1
	done
}

for size in "-x40 -y12" "-x100 -y12"; do
	i=0
	(cd $DIR && $TMUX -f/dev/null new -d -x80 -y24 "stty raw -echo; exec cat $DIR/in") || exit 1
	print '\033[24;1H\033[?1049h\033[?47l' "$size"
	$TMUX resize-window -t%0 -x80 -y12 || exit 1
	print '\033[?47h' "$size"
	$TMUX resize-window -t%0 $size || exit 1
	print '\033[?1049lback' "$size"
	row=$($TMUX display-message -p -t%0 '#{cursor_y}')
	[ "$row" -lt 12 ] || { echo "$size: cursor in row $row of 12"; exit 1; }
	$TMUX capture-pane -p -t%0 | grep -q back || { echo "$size: no text"; exit 1; }
	$TMUX kill-server
	n=0
	while $TMUX has-session 2>/dev/null && [ $n -lt 50 ]; do n=$((n + 1)); sleep 0.1; done
done
exit 0
