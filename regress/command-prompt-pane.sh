#!/bin/sh

# command-prompt -P opens a prompt on the pane: it is drawn over the last row
# of the pane, has the flag ISPANE, runs the template on Enter, goes away on
# Escape or when the pane is killed, and does not take the keys of a
# read-only client. A client that shows only a part of a bigger window can
# draw it too.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
TMUX3="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest3"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	$TMUX3 kill-server 2>/dev/null
	rm -rf "$D"
	exit 1
}
# The last row of the pane is the line before the status line.
row() { $TMUX2 capture-pane -p | sed -n 9p; }
screen() { $TMUX2 capture-pane -p; }

$TMUX new -d -x60 -y10 -s s cat || exit 1
$TMUX set -s escape-time 0 || exit 1
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The prompt is on the last row of the pane, with the input.
$TMUX command-prompt -P -b -p '>' -I abc "set -g @r '%%'" || fail "command-prompt -P"
sleep 0.5
[ "$(row)" = "> abc" ] || fail "row of the prompt: '$(row)'"
# The flags are a format of the prompt.
$TMUX2 send-keys Escape
sleep 0.5
[ "$(row)" != "> abc" ] || fail "Escape did not close the prompt"
$TMUX command-prompt -P -b -p '#{prompt_flags}' || fail "command-prompt -P flags"
sleep 0.5
row | grep -q ISPANE || fail "no ISPANE in '$(row)'"
$TMUX2 send-keys Escape
sleep 0.5

# Enter runs the template.
$TMUX set -g @r none
$TMUX command-prompt -P -b -p '>' "set -g @r '%%'" || fail "command-prompt -P"
sleep 0.5
$TMUX2 send-keys -l hello
$TMUX2 send-keys Enter
sleep 0.5
[ "$($TMUX show -gqv @r)" = hello ] || fail "template not run: '$($TMUX show -gqv @r)'"
[ "$(row)" != "> hello" ] || fail "prompt still open after Enter"

# A command that waits for the prompt returns when it closes, also when the
# pane is killed.
$TMUX neww -d -t s: cat || fail neww
$TMUX splitw -d -t s:0 cat || fail splitw
sleep 0.5
$TMUX set -g @r none
$TMUX command-prompt -P -p '>' -t "$($TMUX list-clients -F '#{client_name}')" "set -g @r '%%'" >"$D/out" 2>&1 &
sleep 0.5
$TMUX2 send-keys -l hi
$TMUX2 send-keys Enter
wait
[ "$($TMUX show -gqv @r)" = hi ] || fail "waiting command: '$($TMUX show -gqv @r)'"

# Kill the pane that has the prompt: the waiting command goes on.
p=$($TMUX display -p -t s:0 '#{pane_id}')
$TMUX select-pane -t "$p"
( $TMUX command-prompt -P -p '>' "set -g @r '%%'" >"$D/out2" 2>&1; echo done >"$D/done" ) &
sleep 0.7
$TMUX kill-pane -t "$p" || fail "kill-pane"
sleep 1
[ -f "$D/done" ] || fail "the waiting command did not end when the pane was killed"
$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped"

# The keys of a read-only client do not reach the prompt.
$TMUX select-window -t s:0
$TMUX command-prompt -P -b -p '>' -I abc "set -g @r '%%'" || fail "command-prompt -P"
$TMUX3 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach -r" || fail "attach -r"
sleep 1
$TMUX3 send-keys -l zzz
$TMUX3 send-keys Enter
sleep 0.5
[ "$(row)" = "> abc" ] || fail "a read-only client changed the prompt: '$(row)'"
[ "$($TMUX show -gqv @r)" = hi ] || fail "a read-only client ran the template: '$($TMUX show -gqv @r)'"
$TMUX2 send-keys Escape
sleep 0.5
$TMUX3 kill-server 2>/dev/null

# A client smaller than the window, scrolled: the prompt is drawn without a crash.
$TMUX set -g window-size manual
$TMUX resize-window -t s:0 -x 100 -y 30
# The cursor is in the last row and at column 90: the client shows the rows from 21 and the
# columns from 41 (a prompt that is cut at the left).
$TMUX respawn-pane -k -t s:0.0 "seq 1 60; printf '%090d' 0; exec cat" || fail "respawn-pane"
sleep 1
in=0123456789012345678901234567890123456789012345678901234567890123456789
$TMUX command-prompt -P -b -p '>' -I "$in" "set -g @r '%%'" || fail "command-prompt -P (big window)"
sleep 0.5
$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped in a big window"
# The column 41 of the prompt is the 39th character of the text.
case "$(row)" in
89012345678901234567890*) ;;
*) fail "cut prompt: '$(row)'" ;;
esac
$TMUX2 send-keys -l def
sleep 0.3
$TMUX2 send-keys Escape
sleep 0.5
$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped in a big window (keys)"
[ -z "$(ls server-panic-*.txt 2>/dev/null)" ] || fail "a panic"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$TMUX3 kill-server 2>/dev/null
rm -rf "$D"
exit 0
