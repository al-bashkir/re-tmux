#!/bin/sh

# The client that runs tmux -c shell-command gives the shell its own path in SHELL, whether the
# client had a SHELL before or not, and the other variables of the client stay.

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

# A shell that records its SHELL and KEEP variables and then runs the command with /bin/sh.
cat >"$DIR/shim" <<EOF
#!/bin/sh
echo "\$SHELL|\$KEEP" >"$DIR/rec"
exec /bin/sh "\$@"
EOF
chmod +x "$DIR/shim"

stop_server $TMUX
$TMUX new-session -d 'sleep 100' || fail "new-session failed"
$TMUX set -g default-shell "$DIR/shim" || fail "set failed"

# No SHELL in the environment of the client.
rm -f "$DIR/rec"
env -u SHELL KEEP=one $TMUX -c 'true' || fail "no SHELL: failed"
[ "$(cat "$DIR/rec")" = "$DIR/shim|one" ] || fail "no SHELL: the shell got '$(cat "$DIR/rec")'"

# Another SHELL in the environment of the client.
rm -f "$DIR/rec"
SHELL=/bin/sh KEEP=two $TMUX -c 'true' || fail "old SHELL: failed"
[ "$(cat "$DIR/rec")" = "$DIR/shim|two" ] || fail "old SHELL: the shell got '$(cat "$DIR/rec")'"
exit 0
