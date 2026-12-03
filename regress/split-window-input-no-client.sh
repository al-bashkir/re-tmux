#!/bin/sh

# split-window -I (and new-pane -I) from the configuration file, where there is
# no client to read the input from, makes an empty pane and does not stop the
# server. Fails on tmux 3.8 on purpose: C reads the flags of the missing client
# and the server stops.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

CFG=$(mktemp)
trap "rm -f $CFG" 0 1 15

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

cat <<'EOF' >$CFG
new-session -d -x80 -y24 'sleep 100'
split-window -d -I
EOF

$TEST_TMUX -f$CFG -Ltest start-server
$TMUX has-session 2>/dev/null || fail "the server stopped"
[ "$($TMUX list-panes -t 0 | wc -l)" -eq 2 ] || fail "panes: $($TMUX list-panes -t 0 2>&1)"

$TMUX kill-server 2>/dev/null
exit 0
