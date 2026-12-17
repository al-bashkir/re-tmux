#!/bin/sh

# The environment of the programs that the server starts with no pane: run-shell, if-shell,
# pipe-pane and display-popup. A shell shows /proc/$$/environ, the array that it was started with,
# so the test sees the order of the variables as well as the names.
# - The variables are the ones of the session, in the order of their names; the ones that were
#   removed (setenv -r) or hidden (setenv -h) are not there.
# - PWD is the directory of the program: the one that was asked for, else the home directory, else /.
# - A popup that runs a shell command has SHELL, set to default-shell (put at the end if the
#   environment had no SHELL). A popup that runs a program with arguments has no SHELL, and the
#   program is found in the PATH of this environment, not in the PATH of the server.
# - pipe-pane runs its shell with the environment of the server process, unchanged.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"

cleanup()
{
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# wait_file FILE: wait (at most 10 s) until the program has written FILE.
wait_file()
{
	n=0
	while [ ! -s "$1" ]; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "no output in $1"
		sleep 0.1
	done
}

# start HOME: a server with a small environment of its own and a session with more variables.
start()
{
	stop_server $TMUX
	env -i TMUX_TMPDIR="$DIR" PATH=/bin:/usr/bin TERM=screen LC_ALL=C.UTF-8 HOME="$1" \
		ZED=z ALPHA=a $TMUX new-session -d -x80 -y24 -s t 'sleep 100' ||
		fail "new-session failed"
	$TMUX set -g default-shell /bin/sh || fail "set default-shell failed"
	$TMUX setenv -g MID m || fail "setenv MID failed"
	$TMUX setenv -g -r ALPHA || fail "setenv -r failed"
	$TMUX setenv -g -h HID h || fail "setenv -h failed"
	$TMUX setenv -t t SESS s || fail "setenv SESS failed"
	$TMUX setenv -g PATH "$DIR/bin:/bin:/usr/bin" || fail "setenv PATH failed"
}

# want HOME PWD [SHELL]: the variables of a job, without TMUX (it holds the pid) and RUN_SUITE.
want()
{
	printf '%s\n' COLORTERM=truecolor "HOME=$1" LC_ALL=C.UTF-8 MID=m \
		"PATH=$DIR/bin:/bin:/usr/bin" "PWD=$2" SESS=s TERM=tmux-256color \
		TERM_PROGRAM=tmux TERM_PROGRAM_VERSION=3.8 "TMUX_TMPDIR=$DIR" ZED=z
	[ -z "$3" ] || printf 'SHELL=%s\n' "$3"
}

# check NAME FILE HOME PWD [SHELL]: the program NAME wrote its environment to FILE.
check()
{
	wait_file "$2"
	want "$3" "$4" "$5" >"$DIR/want"
	# The suite adds RUN_SUITE to every `env -i`.
	tr '\0' '\n' <"$2" | grep -v -e '^TMUX=' -e '^RUN_SUITE=' >"$DIR/got"
	cmp -s "$DIR/want" "$DIR/got" || {
		diff "$DIR/want" "$DIR/got" >&2
		fail "$1: the environment is not the one of tmux 3.8"
	}
	rm "$2"
}

DUMP='cat /proc/$$/environ'
mkdir "$DIR/home" "$DIR/work" "$DIR/bin" || exit 1
cd "$DIR/work" || exit 1

# No home directory that exists: a directory that does not exist falls back to /.
start "$DIR/nohome"
$TMUX run-shell -c "$DIR/none" "$DUMP >$DIR/run" || fail "run-shell failed"
check "run-shell, no home" "$DIR/run" "$DIR/nohome" /

start "$DIR/home"
$TMUX run-shell -c "$DIR/work" "$DUMP >$DIR/run" || fail "run-shell failed"
check "run-shell" "$DIR/run" "$DIR/home" "$DIR/work"

$TMUX run-shell -c "$DIR/none" "$DUMP >$DIR/run" || fail "run-shell failed"
check "run-shell, no directory" "$DIR/run" "$DIR/home" "$DIR/home"

# The client runs in $DIR/work.
$TMUX if-shell "$DUMP >$DIR/if" 'display-message ok' || fail "if-shell failed"
check "if-shell" "$DIR/if" "$DIR/home" "$DIR/work"

pid=$($TMUX display-message -p '#{pid}')
$TMUX pipe-pane -t t:0 "$DUMP >$DIR/pipe" || fail "pipe-pane failed"
wait_file "$DIR/pipe"
cmp -s "$DIR/pipe" "/proc/$pid/environ" || fail "pipe-pane: not the environment of the server"

# The popup needs a client: it runs in a pane of another server.
printf '#!/bin/sh\n%s >"$1"\n' "$DUMP" >"$DIR/bin/dump" || exit 1
chmod +x "$DIR/bin/dump" || exit 1
$TMUX2 new-session -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || fail "outer new-session failed"
n=0
while [ -z "$($TMUX list-clients -F '#{client_name}')" ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no client"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

# display-popup waits for the popup to close, so run it in the background.
$TMUX display-popup -c "$C" -E -d "$DIR/work" "$DUMP >$DIR/popup" &
check "popup, shell command" "$DIR/popup" "$DIR/home" "$DIR/work" /bin/sh

$TMUX display-popup -c "$C" -E -d "$DIR/work" -- dump "$DIR/popup" &
check "popup, program" "$DIR/popup" "$DIR/home" "$DIR/work"

exit 0
