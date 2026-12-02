#!/bin/sh

# The client that started the server is lost while the configuration file is
# still being loaded (tmux d5b1f3ad89): the commands that follow in the file must
# not use the memory of the client. Freed memory is overwritten so that a read
# of it does not go unseen.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null
CFG=$(mktemp) || exit 1

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; rm -f "$CFG" "$PWDOUT"; exit 1; }

PWDOUT=$(mktemp) || exit 1
cat >"$CFG" <<EOF
new-session -d -s second
run-shell 'sleep 2'
new-window -t second "pwd >$PWDOUT; sleep 100"
EOF

# The client waits for the configuration; it is killed before that ends.
MALLOC_PERTURB_=85 $TMUX -f "$CFG" new-session -d -s first &
pid=$!
sleep 1
kill $pid
wait $pid 2>/dev/null
sleep 3

$TMUX has-session -t second 2>/dev/null || fail "server or session gone"
[ "$($TMUX list-windows -t second | wc -l | tr -d ' ')" = 2 ] ||
	fail "windows of the second session: $($TMUX list-windows -t second)"
# The new window starts in the directory of the session.
[ "$(cat "$PWDOUT")" = "$(pwd)" ] ||
	fail "start directory: '$(cat "$PWDOUT")', expected '$(pwd)'"

$TMUX kill-server 2>/dev/null
rm -f "$CFG" "$PWDOUT"
exit 0
