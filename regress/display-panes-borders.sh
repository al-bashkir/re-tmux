#!/bin/sh

# display-panes as a mode draws a preview of the whole window: the panes at
# their place in the layout, the number of each pane as big digits (red for the
# active pane, blue for the others here), and the borders between the panes in
# display-panes-border-style, with a join where a border ends at another one.
# The pane-border-status line of the window is not drawn while the mode zooms
# its pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# Pane 0 is the left half, pane 1 the top right and pane 2 the bottom right.
$TMUX new -d -x80 -y24 -s main 'cat' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g display-panes-format '' || exit 1
$TMUX set -g display-panes-colour colour4 || exit 1
$TMUX set -g display-panes-active-colour colour1 || exit 1
$TMUX splitw -h -t main:0 'cat' || exit 1
$TMUX splitw -v -t main:0.1 'cat' || exit 1
$TMUX select-pane -t main:0.0 || exit 1
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX display-panes -d 0 -t main:0.0 || fail "display-panes"
sleep 1

# The border between the left half and the right half is the column 40 and the
# border between the panes on the right is the row 12, joined to it.
want=""
row=1
while [ $row -le 24 ]; do
	if [ $row -eq 13 ]; then
		line="$(printf '%40s\342\224\234' '')"
		col=1
		while [ $col -le 39 ]; do
			line="$line$(printf '\342\224\200')"
			col=$((col + 1))
		done
	else
		line="$(printf '%40s\342\224\202' '')"
	fi
	want="$want$line
"
	row=$((row + 1))
done
got="$($TMUX2 capture-pane -p -t a)
"
[ "$got" = "$want" ] || { printf '%s' "$got"; fail "the borders are not as expected"; }

# The digits: pane 0 is the active pane. Pane 0 is in the middle of the left
# half and pane 1 in the middle of the top right.
out=$($TMUX2 capture-pane -e -p -t a)
line=$(echo "$out" | sed -n 10p | cat -v)
case "$line" in
*"^[[41m     ^[[49m"*) ;;
*) fail "row 10 has no red digit: '$line'" ;;
esac
line=$(echo "$out" | sed -n 4p | cat -v)
case "$line" in
*"^[[44m ^[[49m"*) ;;
*) fail "row 4 has no blue digit: '$line'" ;;
esac

# The status line of a pane is not in the preview and comes back with the
# pane.
$TMUX send-keys -t main:0.0 q || fail "q"
sleep 0.5
$TMUX set -w -t main:0 pane-border-status top || exit 1
$TMUX display-panes -d 0 -t main:0.0 || fail "display-panes with status"
sleep 1
[ "$($TMUX display-message -p -t main:0.0 '#{pane_height}')" = 24 ] ||
	fail "the pane status line takes a row of the zoomed pane"
$TMUX send-keys -t main:0.0 q || fail "q"
sleep 0.5
[ "$($TMUX display-message -p -t main:0.0 '#{pane_height}')" = 23 ] ||
	fail "the pane status line did not come back"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
