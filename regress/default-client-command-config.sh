#!/bin/sh

# A client that starts the server and has no command runs the
# default-client-command that the configuration file has set (the command is
# chosen after the file is read).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
trap "rm -f $TMP; $TMUX kill-server 2>/dev/null" 0 1 15

# The run-shell makes the file take time, the client is already waiting.
cat >$TMP <<'EOF'
run-shell 'sleep 1'
set -g default-client-command 'new-session -d -s fromconfig'
EOF
$TMUX -f$TMP </dev/null >/dev/null 2>&1
sleep 1
[ "$($TMUX list-sessions -F '#{session_name}' 2>&1)" = fromconfig ] || {
	echo "sessions: $($TMUX list-sessions -F '#{session_name}' 2>&1)"
	exit 1
}

exit 0
