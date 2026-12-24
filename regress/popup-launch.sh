#!/bin/sh

# Fails on tmux 3.8 on purpose: display-popup is a pane after tmux 3.8, so its error names pane-border-lines.
#
# display-popup: what the popup runs and how it is shown. A command in one
# string or in arguments, -e sets variables, -d sets the directory (it is
# expanded), -T gives the title (it is expanded), -E closes the popup when the
# command ends, -EE only when its status is 0, and -C closes it. A border
# type that is not known is an error.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# shown: whether the outer screen shows a popup (the corner of its border).
shown() { $TMUX2 capture-pane -p | grep -q '┌'; }

# gone: wait (at most 5 s) until the popup is closed.
gone()
{
	n=0
	while shown; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the popup is not closed"
		sleep 0.1
	done
}

# result WHAT WANT: wait (at most 5 s) for the file $OUT/r to have the text.
result()
{
	n=0
	while [ "$(cat "$OUT/r" 2>/dev/null)" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: got '$(cat "$OUT/r" 2>/dev/null)', want '$2'"
		sleep 0.1
	done
}

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')
D=$(cd "$OUT" && pwd -P)

# A command in one string, and in arguments (the first is the program).
$TMUX display-popup -c "$C" -E "echo one >$OUT/r" || fail "string"
result "string" one
gone "string"
rm "$OUT/r"
$TMUX display-popup -c "$C" -E sh -c 'echo "$1" >"$2"' sh two "$OUT/r" || fail "arguments"
result "arguments" two
gone "arguments"
rm "$OUT/r"

# -e: the variables of the command.
$TMUX display-popup -c "$C" -E -e FOO=bar -e BAZ=qux \
	"echo \$FOO \$BAZ >$OUT/r" || fail "-e"
result "-e" "bar qux"
gone "-e"
rm "$OUT/r"

# -d: the directory (a format is expanded), and the directory of the session
# when there is no -d.
$TMUX display-popup -c "$C" -E -d "$D" "pwd -P >$OUT/r" || fail "-d"
result "-d" "$D"
gone "-d"
rm "$OUT/r"
$TMUX display-popup -c "$C" -E -d "#{?#{==:1,1},$D,/}" "pwd -P >$OUT/r" || fail "-d format"
result "-d format" "$D"
gone "-d format"
rm "$OUT/r"
$TMUX set -g default-command "sh -c 'echo default >$OUT/r'" || fail "set default-command"
$TMUX display-popup -c "$C" -E || fail "default command"
result "default command" default
gone "default command"
rm "$OUT/r"
$TMUX set -gu default-command || fail "unset default-command"

# -T: the title is expanded and shown in the border.
$TMUX display-popup -c "$C" -T '#{session_name}-title' 'sleep 100' >/dev/null 2>&1 &
n=0
until $TMUX2 capture-pane -p | grep -q 's-title'; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "-T: no title on the screen"
	sleep 0.1
done
$TMUX display-popup -c "$C" -C || fail "-C"
gone "-C"

# -E closes the popup when the command ends, -EE only when the status is 0.
$TMUX display-popup -c "$C" -EE 'exit 1' >/dev/null 2>&1 &
n=0
until shown; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "-EE: no popup"
	sleep 0.1
done
sleep 0.5
shown || fail "-EE: the popup closed on the status 1"
$TMUX display-popup -c "$C" -C || fail "-C after -EE"
gone "-EE"
$TMUX display-popup -c "$C" -EE 'exit 0' || fail "-EE 0"
gone "-EE 0"

# Errors.
out=$($TMUX display-popup -c "$C" -b nonsense 'sleep 100' 2>&1) && fail "-b nonsense: no error"
want "-b nonsense" "$out" "pane-border-lines unknown value: nonsense"
$TMUX2 kill-server

exit 0
