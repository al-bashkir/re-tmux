#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# set -g @bar windows draws the window list: one tab for each window, in the style
# @bar-windows-style, the current one in @bar-windows-current-style, with the text of
# @bar-windows-format (and -current-format): a space, the index, the name with its flags, a space
# by default. A tab is a click range, so a click selects the window. A name with a , and a } in it
# shows as it is and the tabs after it still show. set -g @bar panes draws the panes of the
# current window the same way (@bar-panes-*), and a click selects the pane. When the list is too
# wide for the client, the markers < and > show and the server goes on, also with a very narrow
# client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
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

E=$(printf '\033')
# row N: the row N of the screen counted from the bottom (1 is the last one), without the codes
# and the spaces at the end. styled_row N: the same with the codes.
row() { $TMUX2 capture-pane -p -t0 | tail -n "$1" | head -n 1 | sed 's/ *$//'; }
styled_row() { $TMUX2 capture-pane -ep -t0 | tail -n "$1" | head -n 1; }
# wait_row MESSAGE TEXT: wait until the bar (the last row) is TEXT.
wait_row() {
	want=$2
	wait_until "$1" '[ "$(row 1)" = "$want" ]'
}
# before TEXT: the codes of the last row up to the first TEXT.
before() { styled_row 1 | sed "s/$1.*//"; }
# last_codes TEXT: the sequences of codes that apply to the first TEXT of the last row (those after the last reset).
last_codes() { before "$1" | sed "s/.*${E}\[0m//" | grep -o "${E}\[[0-9;]*m"; }
# has_code TEXT CODE: the last sequence before TEXT has the code (as 1 or 38;2;40;42;54).
has_code() { last_codes "$1" | grep -q "[[;]$2[;m]"; }
# The sleep is for tmux: a press within 0.5 s of the one before is a double click, and a double
# click is not MouseDown1Status.
click() {
	sleep 0.6
	$TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"
}
cur_window() { $TMUX display -p -c "$client" '#{window_index}'; }
cur_pane() { $TMUX display -p -c "$client" '#{pane_index}'; }
# attach WIDTH: an outer server with a client of the width in it, attached to main.
attach() {
	stop_server $TMUX2
	$TMUX2 new -d -x$1 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
		fail "new failed"
	wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
	client=$($TMUX list-clients -F '#{client_name}' | head -n 1)
}

stop_server $TMUX2
stop_server $TMUX

$TMUX new -d -x80 -y24 -s main -n nvim cat || fail "new failed"
$TMUX new-window -d -n zsh cat || fail "new-window failed"
$TMUX new-window -d -n claude cat || fail "new-window failed"
$TMUX select-window -t main:1 || fail "select-window failed"
$TMUX set -sa terminal-features ',xterm-256color:RGB' || fail "set failed"
$TMUX set -s escape-time 0 || fail "set failed"
$TMUX set -g mouse on || fail "set failed"
attach 80

$TMUX set -g @bar windows || fail "set failed"
wait_row "no tabs at column 0" " 0 nvim-  1 zsh*  2 claude"

# The current tab has the current style, the others the style of the tabs.
TAB=48';'2';'68';'71';'90
CUR=48';'2';'98';'114';'164
has_code nvim "$TAB" || fail "nvim has no tab background"
has_code zsh "$CUR" || fail "zsh has no current background"
has_code claude "$TAB" || fail "claude has no tab background"
# The row after the last tab has the colour of the bar again (the same here, so look for the end).
[ "$(styled_row 1 | sed 's/.*claude//' | grep -c "$CUR")" = 0 ] || fail "the current colour runs to the end"

# A format that is set is used at once, a format with a comma too; the current one has its own.
$TMUX set -g @bar-windows-format ' #W ' || fail "set failed"
wait_row "the format is not used" " nvim  1 zsh*  claude"
$TMUX set -g @bar-windows-format ' #W,#I ' || fail "set failed"
wait_row "a comma in the format is not literal" " nvim,0  1 zsh*  claude,2"
$TMUX set -g @bar-windows-current-format '[#W]' || fail "set failed"
wait_row "the current format is not used" " nvim,0 [zsh] claude,2"
$TMUX set -gu @bar-windows-format || fail "set failed"
$TMUX set -gu @bar-windows-current-format || fail "set failed"
wait_row "the default formats are not back" " 0 nvim-  1 zsh*  2 claude"

# A style that is set is used.
$TMUX set -g @bar-windows-current-style bg=colour196 || fail "set failed"
wait_until "the current tab is not red" 'has_code zsh "48;5;196"'
$TMUX set -g @bar-windows-style bg=colour33 || fail "set failed"
wait_until "the tab is not blue" 'has_code claude "48;5;33"'
$TMUX set -gu @bar-windows-current-style || fail "set failed"
$TMUX set -gu @bar-windows-style || fail "set failed"
wait_until "the colours are not back" 'has_code zsh "$CUR" && has_code claude "$TAB"'

# A name with a , and a } in it, and a name with a # and a %, show as they are.
$TMUX rename-window -t main:1 'x,y}' || fail "rename-window failed"
wait_row "the name x,y} is not literal" " 0 nvim-  1 x,y}*  2 claude"
$TMUX rename-window -t main:1 'a#b' || fail "rename-window failed"
wait_row "the name a#b is not literal" " 0 nvim-  1 a#b*  2 claude"
$TMUX rename-window -t main:1 'p%Hq' || fail "rename-window failed"
wait_row "the name p%Hq is not literal" " 0 nvim-  1 p%Hq*  2 claude"
$TMUX rename-window -t main:1 zsh || fail "rename-window failed"
wait_row "the name zsh is not back" " 0 nvim-  1 zsh*  2 claude"

# A click on the claude tab selects the window 2: the tab has the columns 18 to 27.
click 22 24
wait_until "the window is not 2" '[ "$(cur_window)" = 2 ]'
wait_row "the tabs do not follow" " 0 nvim  1 zsh-  2 claude*"
has_code claude "$CUR" || fail "claude is not current"
# A click on the first tab.
click 4 24
wait_until "the window is not 0" '[ "$(cur_window)" = 0 ]'
$TMUX select-window -t main:1 || fail "select-window failed"

# The panes of the current window, with a title each.
$TMUX split-window -d -t main:1 cat || fail "split-window failed"
$TMUX select-pane -t main:1.0 -T aa || fail "select-pane failed"
$TMUX select-pane -t main:1.1 -T bb || fail "select-pane failed"
$TMUX select-pane -t main:1.1 || fail "select-pane failed"
$TMUX set -g @bar panes || fail "set failed"
wait_row "no pane entries" " 0:[aa]-  1:[bb]*"
has_code "0:" "$TAB" || fail "pane 0 has no tab background"
has_code "1:" "$CUR" || fail "pane 1 has no current background"
# A click on the first entry selects the pane 0.
click 4 24
wait_until "the pane is not 0" '[ "$(cur_pane)" = 0 ]'
wait_row "the entries do not follow" " 0:[aa]*  1:[bb]-"
$TMUX set -g @bar-panes-format ' #T ' || fail "set failed"
wait_row "the pane format is not used" " 0:[aa]*  bb"
$TMUX set -gu @bar-panes-format || fail "set failed"

# Both lists: both show, in the order of the words.
$TMUX set -g @bar "windows panes" || fail "set failed"
wait_row "no windows and panes" " 0 nvim-  1 zsh*  2 claude  0:[aa]*  1:[bb]-"
$TMUX set -g @bar "panes windows" || fail "set failed"
wait_row "no panes and windows" " 0:[aa]*  1:[bb]-  0 nvim-  1 zsh*  2 claude"
$TMUX set -g @bar "windows fill panes" || fail "set failed"
wait_until "the panes are not at the right" 'row 1 | grep -q "1:\[bb\]-$"'
row 1 | grep -q "^ 0 nvim-" || fail "the windows are not at the left"
$TMUX set -g @bar windows || fail "set failed"
wait_row "no tabs again" " 0 nvim-  1 zsh*  2 claude"

# More windows than the client has columns: the markers show. 20 columns, then very narrow.
$TMUX kill-pane -t main:1.1 || fail "kill-pane failed"
for i in 3 4 5 6 7 8 9; do
	$TMUX new-window -d -n "w$i" cat || fail "new-window failed"
done
attach 20
$TMUX select-window -t main:5 || fail "select-window failed"
wait_until "no marker in a row of 20 columns" 'row 1 | grep -q "[<>]"'
[ "$(row 1 | wc -m)" -le 21 ] || fail "the row is wider than the client"
$TMUX select-window -t main:0 || fail "select-window failed"
wait_until "no > with the first window" 'row 1 | grep -q ">"'
for w in 4 3 2 1; do
	stop_server $TMUX2
	$TMUX2 new -d -x$w -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
		fail "new failed"
	wait_until "the client did not attach (width $w)" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
	wait_until "the server is dead (width $w)" '[ "$($TMUX display -p ok)" = ok ]'
	$TMUX select-window -t main:5 || fail "select-window failed (width $w)"
	$TMUX set -g @bar "windows panes" || fail "set failed (width $w)"
	$TMUX refresh-client -S 2>/dev/null
	[ "$($TMUX display -p ok)" = ok ] || fail "the server is dead (width $w)"
done

cleanup
exit 0
