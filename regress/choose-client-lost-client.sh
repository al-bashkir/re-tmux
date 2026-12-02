#!/bin/sh

# choose-client keeps the tty name of a client in its list (tmux 7a8f8f5a74
# "Do not use stale pointers in modes"). If the client has gone since the list
# was built, the command still gets the name that the list shows and does not
# read the freed name of the lost client.

PATH=/bin:/usr/bin
TERM=screen
# The server fills freed memory, so a read of the freed name shows.
MALLOC_PERTURB_=85
export MALLOC_PERTURB_

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; rm -f "$OUT"; exit 1; }

# Two clients on the test server, each in a window of the outer server.
$TMUX new -d -x80 -y24 -s main cat || exit 1
$TMUX new -d -x80 -y24 -s other cat || exit 1
# A status line that is not redrawn keeps the list as it was built.
$TMUX set -g status-interval 0 || exit 1
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach -t main" || exit 1
$TMUX2 new-window -d -n b "env TERM=xterm-256color $TMUX attach -t other" || exit 1
sleep 1
tty_b=$($TMUX list-clients -t other -F '#{client_tty}')
[ -n "$tty_b" ] || fail "no client in other"

# The list is built, then the second client goes, then the command runs for
# the item of the client that has gone.
$TMUX choose-client -t main:0 -f '#{==:#{client_session},other}' "run-shell \"echo '%%' >>$OUT\"" || exit 1
sleep 1
$TMUX2 kill-window -t b || exit 1
sleep 1
[ -z "$($TMUX list-clients -t other 2>/dev/null)" ] || fail "client of other is still there"
$TMUX send-keys -t main:0 Enter
sleep 1
[ "$(cat "$OUT")" = "$tty_b" ] || fail "command got '$(cat "$OUT")', not '$tty_b'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
rm -f "$OUT"
exit 0
