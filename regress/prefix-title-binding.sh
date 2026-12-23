#!/bin/sh

# Fails on tmux 3.8 on purpose: the binding sets the title with select-pane -n
# Prefix T opens a command prompt for the title of the pane, filled with the
# current title (tmux 641e75e6e2 "Add T key to change pane title").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y10 cat || exit 1
$TMUX select-pane -T first || exit 1

[ "$($TMUX list-keys -T prefix T)" = 'bind-key  -T prefix T command-prompt -I "#T" { select-pane -n -T "%%" }' ] ||
    fail "T binding: $($TMUX list-keys -T prefix T)"
$TMUX list-keys -N -T prefix | grep -q '^C-b T  *Change the pane title$' || fail "T has no note"

$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The prompt starts with the title; the new text is added to it.
$TMUX2 send-keys C-b T
sleep 0.5
$TMUX2 send-keys -l ' second'
$TMUX2 send-keys Enter
sleep 0.5
[ "$($TMUX display -p '#{pane_title}')" = 'first second' ] ||
    fail "title '$($TMUX display -p '#{pane_title}')', expected 'first second'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
