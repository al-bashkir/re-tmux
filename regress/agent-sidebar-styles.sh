#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# The session, the window and the place (the git branch) of an agent in the sidebar have colours.
# By default the session is bold and has the theme colour blue, the window the theme colour cyan
# and the place the theme colour magenta. The user options @agents-session-style,
# @agents-window-style and @agents-branch-style are styles (as message-style) that replace them at
# once, with colours and attributes; the value default gives plain text, and unsetting the option
# gives the colour by default again. The agent stays dim, and the delimiter and the state stay
# plain. With 3 rows per agent the window and the place keep their colours, and the row of the
# current agent keeps them over the background of the mark.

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
screen() { $TMUX2 capture-pane -p -t0; }
styled() { $TMUX2 capture-pane -ep -t0; }
has_row() { screen | LC_ALL=C.UTF-8 grep -q "$1"; }
# codes TEXT: the escape sequences just before the first TEXT in the sidebar (the first 12 lines).
codes() { styled | head -n 12 | LC_ALL=C.UTF-8 grep -o "\(${E}\[[0-9;]*m\)*$1" | head -n 1; }
# has_codes TEXT CODE...: each CODE (as 1 or 38;5;33) is in the sequences before the TEXT.
has_codes() {
	t=$1
	shift
	c=$(codes "$t")
	for code; do
		echo "$c" | grep -q "[[;]$code[;m]" || return 1
	done
}
# is_plain TEXT: no sequence before the TEXT sets a colour or an attribute (a reset is not one).
is_plain() { ! codes "$1" | grep -q "[[;]\(3[0-8]\|4[0-8]\|[1-9]\)[;m]"; }
# wait_codes MESSAGE TEXT CODE...: wait until has_codes TEXT CODE... succeeds.
wait_codes() {
	m=$1
	shift
	cmd=has_codes
	for a; do
		cmd="$cmd '$a'"
	done
	wait_until "$m ($(codes "$1" | tr "$E" E))" "$cmd"
}
wait_plain() { wait_until "$1" 'is_plain "$2"'; }
state() { $TMUX display -p -t"$1" '#{pane_agent_state}'; }

stop_server $TMUX2
stop_server $TMUX

# A git work tree (a fake .git: there is no git program here) with the branch feat/new-conf.
mkdir -p "$H/repo/.git" || fail "mkdir failed"
echo "ref: refs/heads/feat/new-conf" >"$H/repo/.git/HEAD" || fail "echo failed"

# Window 0 is a plain pane, so nothing is marked; the agent is in window 1.
$TMUX new -d -x120 -y24 -s main cat || fail "new failed"
$TMUX neww -d -n github -c "$H/repo" "$D/claude" || fail "neww failed"
# The theme colours blue, cyan and magenta are 33, 44 and 129 in both themes.
for theme in dark light; do
	$TMUX set -s $theme-theme-blue colour33 || fail "set failed"
	$TMUX set -s $theme-theme-cyan colour44 || fail "set failed"
	$TMUX set -s $theme-theme-magenta colour129 || fail "set failed"
done
$TMUX set -s escape-time 0 || fail "set failed"
$TMUX send-keys -t%1 hello Enter
wait_until "the pane did not become an agent" '[ -n "$(state %1)" ]'
$TMUX2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)
$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"
wait_until "no sidebar" 'screen | head -n 1 | grep -q "^ Agents"'
# The sidebar has the focus now: Escape gives it back (no cursor in reverse video).
$TMUX2 send-keys Escape
wait_until "no branch" 'has_row "^  github · feat/new-conf  *│"'
wait_until "the cursor stays" '! styled | sed -n 2p | grep -q "${E}\[7m"'

# By default the session is bold and blue, the window cyan, the branch magenta.
wait_codes "the session is not bold and blue" main 1 "38;5;33"
has_codes github "38;5;44" || fail "the window is not cyan"
has_codes feat/new-conf "38;5;129" || fail "the branch is not magenta"
# The agent is dim, and the delimiter and the state have no colour.
has_codes claude 2 || fail "the agent is not dim"
is_plain " · " || fail "the delimiter has a colour"
is_plain idle || fail "the state has a colour"

# Each option changes its text at once, with colours and attributes.
$TMUX set -g @agents-session-style fg=red || fail "set failed"
wait_codes "the session is not red" main 31
has_codes main 1 && fail "the session is bold"
$TMUX set -g @agents-window-style fg=green || fail "set failed"
wait_codes "the window is not green" github 32
$TMUX set -g @agents-branch-style fg=colour196,underscore || fail "set failed"
wait_codes "the branch is not red and underlined" feat/new-conf 4 "38;5;196"
has_codes main 31 || fail "the session has changed back"

# The value default gives plain text.
$TMUX set -g @agents-session-style default || fail "set failed"
wait_plain "the session is not plain" main
$TMUX set -g @agents-window-style default || fail "set failed"
wait_plain "the window is not plain" github
$TMUX set -g @agents-branch-style default || fail "set failed"
wait_plain "the branch is not plain" feat/new-conf

# Without the options the colours by default are back.
$TMUX set -gu @agents-session-style || fail "set failed"
$TMUX set -gu @agents-window-style || fail "set failed"
$TMUX set -gu @agents-branch-style || fail "set failed"
wait_codes "the session is not bold and blue again" main 1 "38;5;33"
wait_codes "the window is not cyan again" github "38;5;44"
wait_codes "the branch is not magenta again" feat/new-conf "38;5;129"

# With 3 rows the window and the branch have a row each, with the same colours.
$TMUX set -g @agents-rows 3 || fail "set failed"
wait_until "no row of the branch" 'has_row "^  feat/new-conf  *│"'
has_codes github "38;5;44" || fail "the window is not cyan with 3 rows"
has_codes feat/new-conf "38;5;129" || fail "the branch is not magenta with 3 rows"
$TMUX set -g @agents-window-style fg=green || fail "set failed"
wait_codes "the window is not green with 3 rows" github 32

# The row of the current agent has the background of the mark and keeps the colours.
$TMUX set -gu @agents-window-style || fail "set failed"
$TMUX set -g message-style bg=colour60,fg=colour253 || fail "set failed"
$TMUX select-window -t main:1 || fail "select-window failed"
# (a sequence is only sent where a colour changes, so the background is on the line before the text)
marked() { styled | head -n 12 | LC_ALL=C.UTF-8 grep -m 1 "$1" | grep -q "48;5;60"; }
wait_until "the session has no mark" 'marked main'
has_codes main 1 "38;5;33" || fail "the session is not bold and blue on the mark"
for text in main github feat/new-conf claude; do
	marked "$text" || fail "$text has no mark"
done
has_codes github "38;5;44" || fail "the window is not cyan on the mark"
has_codes feat/new-conf "38;5;129" || fail "the branch is not magenta on the mark"
has_codes claude 2 || fail "the agent is not dim on the mark"

cleanup
exit 0
