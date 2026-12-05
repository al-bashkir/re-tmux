#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# The rows of an entry in the agents sidebar follow @agents-rows. With 1 an agent takes one row
# (the icon row); with 2, or when it is unset, two rows (the icon row, then the window and the
# place); with 3 the first row is the same, the second has the window name and the third the git
# branch or the short path. A click on any row of an entry goes to that agent, whatever the number
# of rows. When not all agents fit, the border column below the title is a scroll bar: an up arrow
# when agents are above the page, a down arrow when agents are below it, and a thumb between them
# that moves down with the page (at the top on the first page, at the bottom on the last one). The
# border is plain when all agents fit.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
H=$(mktemp -d) || exit 1
ln -s /bin/cat "$D/claude" || exit 1

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -f "$D/claude"
	rmdir "$D"
	[ -n "$H" ] && rm -rf "$H"
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -ep -t0 2>&1)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

# screen: the text of the screen of the client.
screen() { $TMUX2 capture-pane -p -t0; }
# has_row PATTERN: a line of the screen matches the pattern (it can end at the border).
has_row() { screen | LC_ALL=C.UTF-8 grep -q "$1"; }
# row N: the line N (counted from 1) of the screen.
row() { screen | sed -n "${1}p"; }
# is_row N PATTERN: the line N of the screen matches the pattern.
is_row() { row "$1" | LC_ALL=C.UTF-8 grep -q "$2"; }
# The agent that the client shows: the session of the client.
where() { $TMUX display -p -c "$client" '#{session_name}'; }
wait_where() {
	want=$1
	wait_until "the client is not in $1, but in '$(where)'" '[ "$(where)" = "$want" ]'
}
# A click is a press and a release, as SGR sequences sent to the client in the outer server. The
# column and the row are counted from 1.
click() { $TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"; }
# nothing_changes ROW: a click on the row leaves the client where it is.
nothing_changes() {
	was=$(where)
	click 5 "$1"
	sleep 0.5
	[ "$(where)" = "$was" ] || fail "the click on row $1 went to '$(where)'"
}
state() { $TMUX display -p -t"$1" '#{pane_agent_state}'; }

stop_server $TMUX2
stop_server $TMUX

mkdir -p "$H/Projects/Work/jobs/workDir" "$H/repo/.git" "$H/repo/src/deep" || fail "mkdir failed"
echo "ref: refs/heads/feat/new-conf" >"$H/repo/.git/HEAD" || fail "echo failed"

# Two sessions with an agent each: Personal (first in the list) works in a git work tree, Work
# Project in a directory. The mouse is on, so a click in the sidebar goes to an agent.
HOME="$H" $TMUX new -d -x120 -y24 -s "Work Project" -n work -c "$H/Projects/Work/jobs/workDir" \
	"$D/claude" || fail "new failed"
$TMUX new -d -x120 -y24 -s Personal -n github -c "$H/repo/src/deep" "$D/claude" ||
	fail "new failed"
$TMUX set -g mouse on || fail "set failed"
for p in %0 %1; do
	$TMUX send-keys -t$p hello Enter
	wait_until "the pane $p did not become an agent" '[ -n "$(state '$p')" ]'
done
$TMUX2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t Personal" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)
$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"
wait_until "no sidebar" 'is_row 1 "^ Agents"'

# Unset: two rows for each agent. A click on either row goes to the agent.
wait_until "no places" 'is_row 3 "^  github · feat/new-conf  *│" && is_row 5 "^  work · ~/P/W/j/workDir  *│"'
is_row 2 "^● Personal · claude  *idle│" || fail "no icon row for Personal"
is_row 4 "^● Work Project · claude  *idle│" || fail "no icon row for Work Project"
click 5 5
wait_where "Work Project"
click 5 3
wait_where Personal

# 1: one row for each agent, the icon row only; the rows below are empty.
$TMUX set -g @agents-rows 1 || fail "set failed"
wait_until "no icon rows" \
	'is_row 2 "^● Personal · claude  *idle│" && is_row 3 "^● Work Project · claude  *idle│"'
is_row 4 "^  *│" || fail "the row below the agents is not empty"
has_row "^  github" && fail "a window name shows with one row"
has_row "^  feat/new-conf" && fail "a branch shows with one row"
click 5 3
wait_where "Work Project"
click 5 2
wait_where Personal
nothing_changes 1
nothing_changes 4
nothing_changes 12

# 3: the icon row, the window name, the branch or the short path.
$TMUX set -g @agents-rows 3 || fail "set failed"
wait_until "no three rows for Personal" \
	'is_row 2 "^● Personal · claude  *idle│" && is_row 3 "^  github  *│" && is_row 4 "^  feat/new-conf  *│"'
is_row 5 "^● Work Project · claude  *idle│" || fail "no icon row for Work Project"
is_row 6 "^  work  *│" || fail "no window row for Work Project"
is_row 7 "^  ~/P/W/j/workDir  *│" || fail "no short path for Work Project"
has_row " · feat" && fail "the branch has a delimiter"
# A click on any of the three rows of an entry goes to it.
click 5 5
wait_where "Work Project"
click 5 4
wait_where Personal
click 5 7
wait_where "Work Project"
click 5 3
wait_where Personal
click 5 6
wait_where "Work Project"
click 5 2
wait_where Personal
nothing_changes 1
nothing_changes 8
nothing_changes 12

# Back to the default and any other value: two rows.
for v in 2 4 x; do
	$TMUX set -g @agents-rows "$v" || fail "set failed"
	wait_until "no two rows for '$v'" \
		'is_row 3 "^  github · feat/new-conf  *│" && is_row 5 "^  work · ~/P/W/j/workDir  *│"'
done
$TMUX set -gu @agents-rows || fail "set failed"

# The scroll bar: it shows in the border column below the title when not all agents fit. Four more
# agents (six in all) and a client of 10 rows (a title and 8 rows of entries, the status line):
# 4 entries fit with two rows each, 8 with one row, 2 with three rows.
for i in 2 3 4 5; do
	$TMUX neww -d -t Personal -n w$i "$D/claude" || fail "neww failed"
	$TMUX send-keys -t%$i hello Enter
	wait_until "the pane %$i did not become an agent" '[ -n "$(state %'$i')" ]'
done
$TMUX2 resize-window -t0 -y 10 || fail "resize-window failed"
# bar: the border column of the 8 rows below the title, as one string.
bar() { screen | sed -n 2,9p | LC_ALL=C.UTF-8 sed 's/^.\{29\}\(.\).*/\1/' | tr -d '\n'; }
wait_bar() {
	want=$1
	wait_until "the scroll bar is '$(bar)', not '$want'" '[ "$(bar)" = "$want" ]'
}
key() { $TMUX2 send-keys "$@"; }
# Focus the sidebar (a prefix a): the selection (the cursor is in reverse video) is the first agent.
key C-b a
wait_until "the sidebar has no focus" '$TMUX2 capture-pane -ep -t0 | grep -q "$(printf "\033\[7m")"'
# The title row keeps the plain border.
is_row 1 "^ Agents  *│" || fail "the title row has no plain border"
# First page: no up arrow, the thumb at the top, a down arrow.
wait_bar "│┃┃┃┃││▼"
# The selection moves down: the page scrolls when the selection is past it.
key j j j
wait_bar "│┃┃┃┃││▼"
key j
wait_bar "▲│┃┃┃┃│▼"
# Last page: an up arrow, the thumb at the bottom, no down arrow.
key j
wait_bar "▲││┃┃┃┃│"
key k
wait_bar "▲│┃┃┃┃│▼"
# One row for each agent: all six fit, the border is plain.
$TMUX set -g @agents-rows 1 || fail "set failed"
wait_bar "││││││││"
has_row "[▲▼┃]" && fail "a scroll bar sign shows when all agents fit"
# Three rows: two agents fit, the selection is the fifth.
$TMUX set -g @agents-rows 3 || fail "set failed"
wait_bar "▲│││┃┃│▼"
key j
wait_bar "▲││││┃┃│"
$TMUX set -gu @agents-rows || fail "set failed"
# A bigger client: all fit again.
$TMUX2 resize-window -t0 -y 24 || fail "resize-window failed"
wait_until "the scroll bar stays" '! has_row "[▲▼┃]"'

cleanup
exit 0
