#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# The word git of @bar shows the repository of the active pane: the symbol (a check mark when
# clean, ! when there are changes), the counts of the changes (A added, M modified, U unmerged,
# D deleted) and the branch. The server runs git in the background, in the directory of the pane
# (a directory with a quote, spaces and a # in its name is one word for the shell), and never
# waits for it. A branch name is text, never a style. The pane of another directory that is not a
# repository shows nothing, or @bar-git-no-repo-message. A command segment of the same name
# (@bar-plugin-git-command) wins over the built-in word.

PATH=/bin:/usr/bin
TERM=screen

command -v git >/dev/null 2>&1 || { echo "git is not installed: skipped"; exit 0; }

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
R="$D/it's a #repo"
cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$D"
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -ep -t0 2>&1 | tr '\033' E)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

# row N: the row N of the screen counted from the bottom (1 is the last one), without the spaces at
# the end.
row() { $TMUX2 capture-pane -p -t0 | tail -n "$1" | head -n 1 | sed 's/ *$//'; }
# wait_row MESSAGE TEXT: wait until the bar (the last row) is TEXT.
wait_row() {
	want=$2
	wait_until "$1 (want: $2)" '[ "$(row 1)" = "$want" ]'
}

# The same git for the script and for the server: no user or system configuration.
GIT_CONFIG_GLOBAL=/dev/null
GIT_CONFIG_NOSYSTEM=1
export GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM
g() { git -C "$R" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false "$@"; }

mkdir "$R" "$D/plain" || exit 1
g init -q -b main || exit 1
echo one >"$R/one.txt"
g add one.txt || exit 1
g commit -q -m first || exit 1

$TMUX new -d -x120 -y24 -s main -c "$R" cat || fail "new failed"
$TMUX set -s escape-time 0 || fail "set failed"
$TMUX set -g status-interval 1 || fail "set failed"
$TMUX set -g @bar-style bg=colour236,fg=colour253 || fail "set failed"
$TMUX set -g @bar-git-interval 1 || fail "set failed"
$TMUX2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'

# A clean repository, in a directory that is hard to quote.
$TMUX set -g @bar git || fail "set failed"
wait_row "a clean repository is not shown" " ✓ main"

# One added file.
echo two >"$R/new"
g add new || fail "add failed"
wait_row "an added file is not counted" " ! 1A main"

# A branch name with a # is text.
g checkout -q -b 'fix#1' || fail "checkout failed"
wait_row "the branch name is not shown as it is" " ! 1A fix#1"

# Another directory that is no repository: nothing, then the message.
$TMUX new-window -c "$D/plain" cat || fail "new-window failed"
wait_row "a directory that is no repository has a block" ""
$TMUX set -g @bar-git-no-repo-message none || fail "set failed"
wait_row "the no repository message is not shown" " none"
$TMUX set -gu @bar-git-no-repo-message || fail "set failed"
wait_row "the message is still shown" ""

# Back in the repository, a command segment of the same name wins.
$TMUX select-window -t:0 || fail "select-window failed"
wait_row "the repository is not shown again" " ! 1A fix#1"
$TMUX set -g @bar-plugin-git-command 'echo mine' || fail "set failed"
wait_row "the command segment does not win" " mine"

cleanup
exit 0
