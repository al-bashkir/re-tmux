#!/bin/sh
# Fails on tmux 3.8 on purpose: the scope has no OOMPolicy=continue, and names a system unit.
# Each pane moves itself into a new systemd scope (tmux-spawn-UUID.scope, in the user manager)
# before it runs, so that systemd-oomd can stop one pane and not the whole server. tmux 3.8 does
# this when it is built with libsystemd and cgroups. Two panes are in two different scopes.
# Skipped when the user manager of systemd is not running.
. ./regress-common.inc
PATH=/bin:/usr/bin
TERM=screen
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
# The clean environment of tools/regress-suite.sh has no XDG_RUNTIME_DIR, and sd-bus needs it.
if [ -z "$XDG_RUNTIME_DIR" ] && [ -S "/run/user/$(id -u)/bus" ]; then
	XDG_RUNTIME_DIR="/run/user/$(id -u)"
	export XDG_RUNTIME_DIR
fi
[ -S "$XDG_RUNTIME_DIR/bus" ] || {
	echo "no session bus of systemd: skipped"
	exit 0
}
case "$(systemctl --user is-system-running 2>/dev/null)" in
running | degraded) ;;
*)
	echo "the user manager of systemd is not running: skipped"
	exit 0
	;;
esac
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest-sdcg"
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
# scope PID: the tmux-spawn scope of the process, or nothing.
scope()
{
	sed -n 's|^.*/\(tmux-spawn-[0-9a-f-]*\.scope\)$|\1|p' "/proc/$1/cgroup" 2>/dev/null
}
# wait_scope PID: wait (at most 10 s) until the process is in a tmux-spawn scope, and set SCOPE.
wait_scope()
{
	n=0
	while [ -z "$(scope "$1")" ]; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "the pane $1 is not in a tmux-spawn scope: $(cat "/proc/$1/cgroup")"
		sleep 0.1
	done
	SCOPE=$(scope "$1")
}

stop_server $TMUX
$TMUX new-session -d -s sdcg 'sleep 1000' || fail "new-session failed"
PANE1=$($TMUX display-message -p -t sdcg:0.0 '#{pane_pid}')
wait_scope "$PANE1"
SCOPE1=$SCOPE
case "$SCOPE1" in
tmux-spawn-????????-????-????-????-????????????.scope) ;;
*) fail "the name of the scope is wrong: $SCOPE1" ;;
esac
# The server is not in the scope of a pane.
SERVER=$($TMUX display-message -p '#{pid}')
[ -z "$(scope "$SERVER")" ] || fail "the server is in a tmux-spawn scope"

# The properties that tmux sets on the scope of the first pane.
prop()
{
	systemctl --user show -p "$1" --value "$2"
}
[ "$(prop Description "$SCOPE1")" = "tmux child pane $PANE1 launched by process $SERVER" ] ||
	fail "the description is wrong: $(prop Description "$SCOPE1")"
[ "$(prop SendSIGHUP "$SCOPE1")" = yes ] || fail "SendSIGHUP is not yes"
[ "$(prop CollectMode "$SCOPE1")" = inactive-or-failed ] ||
	fail "CollectMode is wrong: $(prop CollectMode "$SCOPE1")"
# The OOM killer takes one process, not the whole pane (systemd 253 or later).
if [ "$(systemctl --version | awk 'NR == 1 { print $2 }')" -ge 253 ]; then
	[ "$(prop OOMPolicy "$SCOPE1")" = continue ] ||
		fail "OOMPolicy is wrong: $(prop OOMPolicy "$SCOPE1")"
fi
# The unit of the user manager that started the server: the scope is part of it and in its slice.
# A unit of the system manager is not named. ps asks libsystemd for the units.
UNIT=$(ps -o uunit= -p "$SERVER" 2>/dev/null | tr -d ' ')
case "$UNIT" in
'' | -)
	UNIT=$(ps -o unit= -p "$SERVER" 2>/dev/null | tr -d ' ')
	case " $(prop PartOf "$SCOPE1") " in
	*" ${UNIT:--} "*) fail "PartOf of the scope names a system unit: $UNIT" ;;
	esac
	;;
*)
	for p in PartOf Before; do
		case " $(prop $p "$SCOPE1") " in
		*" $UNIT "*) ;;
		*) fail "$p of the scope has no $UNIT: $(prop $p "$SCOPE1")" ;;
		esac
	done
	[ "$(prop Slice "$SCOPE1")" = "$(prop Slice "$UNIT")" ] ||
		fail "the slice of the scope is $(prop Slice "$SCOPE1"), not the one of $UNIT"
	;;
esac

$TMUX split-window -d -t sdcg:0 'sleep 1000' || fail "split-window failed"
PANE2=$($TMUX list-panes -t sdcg:0 -F '#{pane_pid}' | grep -v "^$PANE1\$")
[ -n "$PANE2" ] || fail "no second pane"
wait_scope "$PANE2"
SCOPE2=$SCOPE
[ "$SCOPE1" != "$SCOPE2" ] || fail "the two panes are in the same scope $SCOPE1"
exit 0
