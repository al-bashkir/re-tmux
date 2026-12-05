#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# The two rows of an entry in the agents sidebar. The first row has a dot, the session in bold, a
# delimiter, the agent dimmed, and the state at the right. The second row has the window and, after
# a delimiter, the git branch of the directory of the agent when it is in a git work tree (a .git
# directory above it, found without a git program), else its path in a short form: the home
# directory is ~ and each directory but the last is its first character. A text that does not fit
# in the sidebar is cut with an ellipsis, and no row is wider than the sidebar.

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

E=$(printf '\033')
# screen: the text of the screen of the client; styled: the same with its escape sequences.
screen() { $TMUX2 capture-pane -p -t0; }
styled() { $TMUX2 capture-pane -ep -t0; }
# has_row PATTERN: a line of the screen matches the pattern (it can end at the border).
has_row() { screen | LC_ALL=C.UTF-8 grep -q "$1"; }
# sidebar_rows N: the first N lines of the screen up to the border (the first │ of a line).
sidebar_rows() { screen | head -n "$1" | LC_ALL=C.UTF-8 sed 's/│.*$//'; }
# no_row_is_wider N CELLS: each of the first N lines of the sidebar has CELLS cells before the
# border.
no_row_is_wider() {
	sidebar_rows "$1" | while IFS= read -r line; do
		[ "$(printf '%s' "$line" | LC_ALL=C.UTF-8 wc -m)" -eq "$2" ] || exit 1
	done
}
state() { $TMUX display -p -t"$1" '#{pane_agent_state}'; }

stop_server $TMUX2
stop_server $TMUX

# A home directory with a directory of work, and a git work tree (a fake .git: there is no git
# program here) that has a directory below it.
mkdir -p "$H/Projects/Work/jobs/workDir" "$H/repo/.git" "$H/repo/src/deep" || fail "mkdir failed"
echo "ref: refs/heads/feat/new-conf" >"$H/repo/.git/HEAD" || fail "echo failed"

# Two sessions with an agent each: the first works in a directory, the second in a work tree.
HOME="$H" $TMUX new -d -x120 -y24 -s "Work Project" -n work -c "$H/Projects/Work/jobs/workDir" \
	"$D/claude" || fail "new failed"
$TMUX new -d -x120 -y24 -s Personal -n github -c "$H/repo/src/deep" "$D/claude" ||
	fail "new failed"
for p in %0 %1; do
	$TMUX send-keys -t$p hello Enter
	wait_until "the pane $p did not become an agent" '[ -n "$(state '$p')" ]'
done
$TMUX2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t Personal" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)
$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"
wait_until "no sidebar" 'screen | head -n 1 | grep -q "^ Agents"'

# The first row: the session, the agent and the state. The second row: the window, and the
# branch or the short path (the agents tick finds the place within a second).
wait_until "no first row for Work Project" \
	'has_row "^● Work Project · claude  *idle│"'
wait_until "no short path" 'has_row "^  work · ~/P/W/j/workDir  *│"'
wait_until "no first row for Personal" 'has_row "^● Personal · claude  *idle│"'
wait_until "no branch" 'has_row "^  github · feat/new-conf  *│"'

# The session is bold (and has a colour, so other sequences can come between), the agent is dim, the
# delimiter and the state have neither.
styled | grep -q "[;[]1[;m]\(${E}\[[0-9;]*m\)*Work Project" || fail "the session is not bold"
styled | grep -q "[;[]2[;m]claude" || fail "the agent is not dim"
styled | grep "Work Project" | grep -q "[;[]1[;m]claude" && fail "the agent is bold"
styled | grep "Work Project" | grep -q "[;[]2[;m]\(${E}\[[0-9;]*m\)*Work Project" && fail "the session is dim"

# A branch that changes shows at the next tick; a directory that is not in a work tree shows its
# path when the work tree has gone.
echo "ref: refs/heads/other" >"$H/repo/.git/HEAD" || fail "echo failed"
wait_until "the branch did not change" 'has_row "^  github · other  *│"'
rm -rf "$H/repo/.git"
wait_until "no path in place of the branch" 'has_row "^  github · ~/r/s/deep  *│"'

# The icon is a dot by default. With @agents-icons nerd it is a Nerd Font icon of the state: a
# spinner (working), an exclamation mark in a circle (blocked), a check mark in a circle (done)
# and an empty circle (idle). The colour of the state stays.
$TMUX set -g @agents-icons nerd || fail "set failed"
for pair in working:'\357\204\220' blocked:'\357\201\252' done:'\357\201\230' idle:'\357\204\214'; do
	icon=$(printf "${pair#*:}")
	$TMUX set-agent-state -t%0 "${pair%%:*}" || fail "set-agent-state failed"
	wait_until "no nerd icon for ${pair%%:*}" 'has_row "^$icon Work .* ${pair%%:*}│"'
done
has_row "^$icon Personal · claude  *idle│" || fail "no nerd icon for the other agent"
$TMUX set -g @agents-icons dot || fail "set failed"
wait_until "the dot is not back" 'has_row "^● Work Project · claude  *idle│"'

# @agents-icon-<state> is a text of at most two cells that replaces the icon of that state. It
# wins over the preset, and the cells that it takes move the other texts.
$TMUX set -g @agents-icon-idle x || fail "set failed"
wait_until "no x for the idle agents" \
	'has_row "^x Work Project · claude  *idle│" && has_row "^x Personal · claude  *idle│"'
$TMUX set -g @agents-icons nerd || fail "set failed"
$TMUX set -g @agents-icon-idle abc || fail "set failed"
wait_until "no ab for the idle agents" 'has_row "^ab Work Project · claude  *idle│"'
$TMUX set -g @agents-icon-idle "" || fail "set failed"
wait_until "the icon of the preset is not back" 'has_row "^$icon Work Project · claude  *idle│"'
$TMUX set -gu @agents-icon-idle || fail "set failed"
$TMUX set -gu @agents-icons || fail "set failed"
wait_until "the dot is not back" 'has_row "^● Work Project · claude  *idle│"'

# A narrow sidebar: 12 columns, 11 cells before the border. The texts are cut with an ellipsis,
# and no row is wider than the sidebar. The title, two entries of two rows: 5 rows.
$TMUX set -g @agents-width 12 || fail "set failed"
wait_until "the sidebar is not 12 wide" '[ "$($TMUX display -p -t Personal:0 "#{window_width}")" = 108 ]'
wait_until "no ellipsis" 'sidebar_rows 5 | grep -q "…"'
wait_until "a row is not 11 cells wide" 'no_row_is_wider 5 11'
sidebar_rows 5 | grep -q "…" || fail "no ellipsis"

cleanup
exit 0
