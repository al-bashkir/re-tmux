#!/bin/sh
# Fails on tmux 3.8 on purpose: the cell of the cursor is part of the prompt's width.

# tmux 4a06a1f296: the label and the input of a prompt are placed together, so
# a message-style with align=centre or align=right moves the whole prompt (and
# the cursor and the mouse follow), and fill= clears the line first.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y6 cat || exit 1
# A status line with nothing in it, so the prompt is the only text.
$TMUX set -g status-left '' || exit 1
$TMUX set -g status-right '' || exit 1
$TMUX set -g window-status-format '' || exit 1
$TMUX set -g window-status-current-format '' || exit 1
$TMUX set -g status-style 'bg=default,fg=default' || exit 1
$TMUX2 new -d -x40 -y6 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
OUTER=$($TMUX2 list-panes -F '#{pane_id}' | head -1)
[ -n "$OUTER" ] || fail "no outer pane"
client=$($TMUX list-clients -F '#{client_name}')

# chk message-style input prompt expected-line: the last line of the client with the prompt open.
chk() {
	$TMUX set -g message-style "$1" || fail "set message-style $1"
	$TMUX command-prompt -b -t "$client" -p "$3" -I "$2" 'display-message x' || fail "command-prompt"
	sleep 0.5
	got=$($TMUX2 capture-pane -p -t "$OUTER" | tail -n 1)
	$TMUX send-keys -K -c "$client" Escape
	sleep 0.3
	[ "$got" = "$4" ] || fail "$1 '$2' '$3': expected [$4], got [$got]"
}
# The same with the attributes of the line.
chka() {
	$TMUX set -g message-style "$1" || fail "set message-style $1"
	$TMUX command-prompt -b -t "$client" -p "$3" -I "$2" 'display-message x' || fail "command-prompt"
	sleep 0.5
	got=$($TMUX2 capture-pane -p -e -t "$OUTER" | tail -n 1 | cat -v)
	$TMUX send-keys -K -c "$client" Escape
	sleep 0.3
	[ "$got" = "$4" ] || fail "$1 '$2' '$3': expected [$4], got [$got]"
}

LONG=abcdefghijklmnopqrstuvwxyzabcdefghijklmnop
chk align=left abc name: 'name: abc'
chk align=centre abc name: '               name: abc'
chk align=right abc name: '                              name: abc'
chk align=absolute-centre abc name: '               name: abc'
chk align=centre $LONG name: 'name: jklmnopqrstuvwxyzabcdefghijklmnop'
chk align=right $LONG name: 'name: jklmnopqrstuvwxyzabcdefghijklmnop'
chk align=centre '' name: '                name:'
chk align=centre abc 'a long long long long long label:' ' a long long long long long label: abc'
chk align=right,fill=blue abc name: '                              name: abc'
chka align=centre,fill=blue abc name: '^[[44m               ^[[49mname: abc ^[[44m'
chka align=centre,bg=red,fill=green abc name: '^[[42m               ^[[41mname: abc ^[[42m'

# The cursor is at the end of the text, and a click on the second character puts it before it.
$TMUX set -g mouse on || fail "mouse"
$TMUX set -g message-style align=centre || fail "message-style"
$TMUX command-prompt -b -t "$client" -p 'name:' -I abc 'set -g @r "%%"' || fail "command-prompt"
sleep 0.5
[ "$($TMUX2 display-message -p -t "$OUTER" '#{cursor_x}')" = 24 ] ||
	fail "cursor at $($TMUX2 display-message -p -t "$OUTER" '#{cursor_x}')"
$TMUX2 send-keys -t "$OUTER" -l "$(printf '\033[<0;23;6M\033[<0;23;6m')"
sleep 0.5
$TMUX send-keys -K -c "$client" X Enter
sleep 0.5
[ "$($TMUX show -gqv @r)" = aXbc ] || fail "click: got '$($TMUX show -gqv @r)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
