#!/bin/sh

# CSI L (insert lines) and CSI M (delete lines) with the cursor above or below
# the scroll region work on the whole screen, not on the region. With the
# cursor in the region they work on the region, and a count that is larger
# than the lines left in the region is cut. CSI 3 J deletes the history. No
# line of the screen is wrapped, so the result is the same on tmux 3.8 and
# in retmux.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# wait_for_title NAME: wait up to 30 seconds until the pane NAME has the title
# DONE. The pane sets it after its other output, so the output is parsed.
wait_for_title() {
	i=0
	while [ $i -lt 300 ]; do
		[ "$($TMUX display -p -t "$1:" '#{pane_title}')" = DONE ] && return 0
		i=$((i + 1))
		sleep 0.1
	done
	return 1
}

$TMUX new -d -s keep -x80 -y24 'sleep 100' || exit 1

# check NAME OUTPUT WANT: OUTPUT is printed in a pane of 10 columns and 8
# rows. WANT is the screen with "/" between the rows and "." for an empty row.
check() {
	$TMUX new -d -s "$1" -x10 -y8 "printf '$2\033]2;DONE\007'; sleep 100" || fail "$1: new-session"
	wait_for_title "$1" || fail "$1: the pane did not finish"
	out=$($TMUX capturep -p -t "$1:" | sed 's/^$/./' | paste -sd/ -)
	[ "$out" = "$3" ] || fail "$1: got '$out', want '$3'"
}

# Rows A to H, then a scroll region of the rows 3 to 6 (the cursor goes home).
FILL='A\r\nB\r\nC\r\nD\r\nE\r\nF\r\nG\r\nH\033[3;6r'

# Cursor above the region (row 2): all rows below it move.
check il-above "$FILL\033[2;1H\033[2L" 'A/././B/C/D/E/F'
check dl-above "$FILL\033[2;1H\033[2M" 'A/D/E/F/G/H/./.'

# Cursor below the region (row 7): only the rows below it move.
check il-below "$FILL\033[7;1H\033[L" 'A/B/C/D/E/F/./G'
check dl-below "$FILL\033[7;1H\033[M" 'A/B/C/D/E/F/H/.'

# A count that is larger than the screen below the cursor is cut. tmux 3.8
# moves the lines that fit and clears only the rows that these lines leave: for
# an insert of all rows below the cursor it moves no line and clears no row,
# so the screen stays as it is. With 6 rows it moves row 2 to row 8.
check il-above-large "$FILL\033[2;1H\033[99L" 'A/B/C/D/E/F/G/H'
check il-above-six "$FILL\033[2;1H\033[6L" 'A/./C/D/E/F/G/B'
check dl-below-large "$FILL\033[7;1H\033[99M" 'A/B/C/D/E/F/./.'

# Cursor in the region: only the region changes.
check il-in "$FILL\033[4;1H\033[2L" 'A/B/C/././D/G/H'
check dl-in "$FILL\033[4;1H\033[2M" 'A/B/C/F/././G/H'
check il-in-one "$FILL\033[4;1H\033[L" 'A/B/C/./D/E/G/H'
check dl-in-one "$FILL\033[4;1H\033[M" 'A/B/C/E/F/./G/H'

# A count that is larger than the rest of the region is cut to it.
check il-in-large "$FILL\033[4;1H\033[99L" 'A/B/C/./././G/H'
check dl-in-large "$FILL\033[4;1H\033[99M" 'A/B/C/./././G/H'
# A count of 0 is 1.
check il-zero "$FILL\033[4;1H\033[0L" 'A/B/C/./D/E/G/H'

# CSI 3 J deletes the history and keeps the screen.
GO=$(mktemp -u)
trap 'rm -f "$GO"' 0
$TMUX new -d -s hist -x10 -y4 "seq 1 30; while [ ! -f $GO ]; do sleep 0.1; done; printf '\033[3J\033]2;DONE\007'; sleep 100" || fail "hist: new-session"
i=0
while [ "$($TMUX display -p -t hist: '#{history_size}')" != 27 ]; do
	i=$((i + 1))
	[ $i -lt 300 ] || fail "hist: history_size before is '$($TMUX display -p -t hist: '#{history_size}')'"
	sleep 0.1
done
out=$($TMUX capturep -p -t hist: | paste -sd/ -)
[ "$out" = "28/29/30/" ] || fail "hist: screen before: '$out'"
: >"$GO"
wait_for_title hist || fail "hist: the pane did not finish"
[ "$($TMUX display -p -t hist: '#{history_size}')" = 0 ] || fail "hist: history_size after is '$($TMUX display -p -t hist: '#{history_size}')'"
out=$($TMUX capturep -p -t hist: | paste -sd/ -)
[ "$out" = "28/29/30/" ] || fail "hist: screen after: '$out'"

$TMUX kill-server 2>/dev/null
exit 0
