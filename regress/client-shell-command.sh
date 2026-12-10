#!/bin/sh

# tmux -c shell-command asks the server for its default-shell (MSG_SHELL) and runs the command
# with it: the client executes DEFAULT-SHELL -c COMMAND, argv[0] is the path of the shell, the
# output goes to the terminal of the client and the exit status of the command is the one of the
# client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX="$TEST_TMUX -f/dev/null -S $DIR/sock"

cleanup()
{
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# A shell that records its arguments and then runs the command with /bin/sh.
cat >"$DIR/shim" <<EOF
#!/bin/sh
echo "\$0|\$1|\$2" >"$DIR/rec"
exec /bin/sh "\$@"
EOF
chmod +x "$DIR/shim"

stop_server $TMUX
$TMUX new-session -d 'sleep 100' || fail "new-session failed"
$TMUX set -g default-shell "$DIR/shim" || fail "set failed"

# SHELL is /bin/sh in the environment of the client: the shell of the server decides.
out=$(SHELL=/bin/sh $TMUX -c 'echo out; exit 3' 2>&1)
rc=$?
[ "$rc" = 3 ] || fail "exit status $rc, want 3"
[ "$out" = out ] || fail "output '$out', want 'out'"
[ "$(cat "$DIR/rec")" = "$DIR/shim|-c|echo out; exit 3" ] || fail "the shell got '$(cat "$DIR/rec")'"
exit 0
