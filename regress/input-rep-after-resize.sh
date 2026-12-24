#!/bin/sh

# In the alternate screen a pane that becomes narrower keeps its cursor column,
# so the cursor can be past the last column. REP (CSI b) with a large count
# then writes nothing without wrap (DECAWM off), and the server answers at once.
# ICH, DCH and ECH also have no columns to change there.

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
	while [ "$(timeout 5 $TMUX display-message -p -t%0 '#{pane_title}' 2>&1)" != step$i ]; do
		n=$((n + 1))
		[ $n -lt 20 ] || { echo "no answer after: $1"; exit 1; }
		sleep 0.1
	done
}

i=0
(cd $DIR && $TMUX -f/dev/null new -d -x80 -y5 "stty raw -echo; exec cat $DIR/in") || exit 1
print '\033[?7l\033[?1049h\033[1;71H'
# REP needs the character directly before it, so no title follows this one.
printf 'a' >&3
n=0
while [ "$($TMUX display-message -p -t%0 '#{cursor_x}')" != 71 ]; do
	n=$((n + 1))
	[ $n -lt 50 ] || { echo "the character did not come"; exit 1; }
	sleep 0.1
done
$TMUX resize-window -t%0 -x40 -y5 || exit 1
[ "$($TMUX display-message -p -t%0 '#{cursor_x} #{pane_width}')" = "71 40" ] || {
	echo "cursor and width: $($TMUX display-message -p -t%0 '#{cursor_x} #{pane_width}')"
	exit 1
}

start=$(date +%s)
for seq in '\033[2147483647b' '\033[5@' '\033[5P' '\033[5X'; do
	print "$seq"
done
took=$(($(date +%s) - start))
[ $took -lt 5 ] || { echo "the server needed $took s"; exit 1; }
out=$($TMUX capture-pane -p -t%0 | tr -d '\n')
[ -z "$out" ] || { echo "text in the pane: [$out]"; exit 1; }
exit 0
