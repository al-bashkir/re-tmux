#!/bin/sh

# tmux -c shell-command runs the command with /bin/sh when the default-shell of the server is not a
# suitable shell any more (here a file that is no longer executable).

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

# A shell that records its use and then runs the command with /bin/sh.
cat >"$DIR/shim" <<EOF
#!/bin/sh
echo used >"$DIR/rec"
exec /bin/sh "\$@"
EOF
chmod +x "$DIR/shim"

stop_server $TMUX
$TMUX new-session -d 'sleep 100' || fail "new-session failed"
$TMUX set -g default-shell "$DIR/shim" || fail "set failed"

# The shell is good: the server gives it.
out=$(SHELL=/bin/true $TMUX -c 'echo one' 2>&1)
[ "$out" = one ] || fail "output '$out', want 'one'"
[ "$(cat "$DIR/rec")" = used ] || fail "the shell was not used"
rm "$DIR/rec"

# The shell is not executable any more: the server gives /bin/sh.
chmod -x "$DIR/shim"
out=$(SHELL=/bin/true $TMUX -c 'echo two' 2>&1)
[ "$out" = two ] || fail "output '$out', want 'two'"
[ ! -e "$DIR/rec" ] || fail "the shell that is not suitable was used"
exit 0
