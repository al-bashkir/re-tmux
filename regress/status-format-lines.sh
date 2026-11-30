#!/bin/sh

# The default second status line lists the panes ("P:") and the third lists
# the sessions ("S:", the session of the client has a "*"), with the styles
# pane-status-style, pane-status-current-style, session-status-style and
# session-status-current-style. A click on the status line (MouseDown1Status)
# runs switch-client so it can pick a session or pane as well as a window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

LC_ALL=C.UTF-8 $TMUX new -d -s abc -x80 -y8 cat || exit 1
$TMUX new -d -s def cat || exit 1
$TMUX set -g status 3 || exit 1
$TMUX set -g mouse on || exit 1
$TMUX split-window -t abc: cat || exit 1

for o in pane-status-style pane-status-current-style session-status-style \
    session-status-current-style; do
	$TMUX show -gwv $o >/dev/null || fail "no option $o"
done
$TMUX set -wg session-status-style fg=red || fail "set session-status-style"
$TMUX set -wg session-status-style default

$TMUX list-keys -T root MouseDown1Status|grep -q 'switch-client' ||
	fail "MouseDown1Status: $($TMUX list-keys -T root MouseDown1Status)"

$TMUX2 new -d -x80 -y8 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t abc" || exit 1
sleep 1
screen=$($TMUX2 capture-pane -p)

# The last two lines are the second and third status lines.
panes=$(echo "$screen" | tail -2 | head -1)
sessions=$(echo "$screen" | tail -1)
echo "$panes" | grep -q 'P:' || fail "panes line: '$panes'"
echo "$sessions" | grep -q 'S: abc\* def' || fail "sessions line: '$sessions'"

# A click on the first pane after "P: " selects it (the second pane is active).
[ "$($TMUX display -p -t abc: '#{pane_index}')" = 1 ] || fail "active pane is not 1"
col=$(( $(printf '%s' "${panes%%P: *}" | wc -c) + 5 ))
$TMUX2 send-keys -l "$(printf '\033[<0;%d;7M\033[<0;%d;7m' $col $col)"
sleep 0.5
now=$($TMUX display -p -t abc: '#{pane_index}')
[ "$now" = 0 ] || fail "click on pane 0: active pane '$now'"

# A click on "def" on the last line switches the client to that session.
col=$(( $(printf '%s' "${sessions%%def*}" | wc -c) + 2 ))
$TMUX2 send-keys -l "$(printf '\033[<0;%d;8M\033[<0;%d;8m' $col $col)"
sleep 0.5
now=$($TMUX list-clients -F '#{session_name}')
[ "$now" = def ] || fail "click on def: client session '$now'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
