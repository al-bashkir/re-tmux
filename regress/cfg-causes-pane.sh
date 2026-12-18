#!/bin/sh

# The errors of the config file are kept until a client attaches: then the
# active pane goes to view mode with one line for each error (file:line: text),
# and the commands of the file that did not fail have run. A file with a syntax
# error runs no command and has one cause. The causes are shown once: a pane
# that leaves view mode does not get them again when another client attaches.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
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

# attach NAME: a client in a window of the outer server; wait until it is
# attached ($1 clients).
attach()
{
	$TMUX2 new-window -d -n "$1" "env TERM=xterm-256color $TMUX attach; sleep 100" ||
		fail "outer window failed"
	n=0
	until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "not $2 clients attached"
		sleep 0.1
	done
}

# lines NAME N: the first N lines of the outer window NAME (the pane of the
# view mode shows the causes there), when they are the causes.
lines()
{
	n=0
	while :; do
		got=$($TMUX2 capture-pane -p -t "$1" | head -n "$2")
		case $got in *"$3"*) echo "$got"; return 0 ;; esac
		n=$((n + 1))
		[ $n -le 50 ] || fail "outer window $1: no '$3' in '$got'"
		sleep 0.1
	done
}

# Two commands fail, the others run; the server has no client yet.
printf '%s\n' \
	'set -g @one 1' \
	'load-buffer /nonexistent/a' \
	'set -g @two 2' \
	'load-buffer /nonexistent/b' >"$OUT/conf" || fail "write conf failed"
$TEST_TMUX -f "$OUT/conf" -Ltest new-session -d -s main -x 80 -y 24 cat || fail "new-session failed"
want "commands that work" "$($TMUX show-options -gv @one)$($TMUX show-options -gv @two)" "12"
want "no view mode yet" "$($TMUX display-message -p -t main: '#{pane_in_mode}:#{pane_mode}')" "0:"

$TMUX2 new-session -d -x 80 -y 24 -n first "sleep 100" || fail "outer new-session failed"
attach a 1
want "view mode" "$($TMUX display-message -p -t main: '#{pane_in_mode}:#{pane_mode}')" "1:view-mode"
got=$(lines a 2 "No such file or directory: /nonexistent/b" | sed 's/  *\[[0-9]*\/[0-9]*\]$//')
want "causes" "$got" "$OUT/conf:2: No such file or directory: /nonexistent/a
$OUT/conf:4: No such file or directory: /nonexistent/b"

# The causes are shown once: after the pane leaves view mode, another client
# does not show them again.
$TMUX send-keys -t main: -X cancel || fail "cancel failed"
want "cancel" "$($TMUX display-message -p -t main: '#{pane_in_mode}')" 0
attach b 2
want "once" "$($TMUX display-message -p -t main: '#{pane_in_mode}')" 0
$TMUX kill-server
n=0
while $TMUX has-session 2>/dev/null; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the server did not exit"
	sleep 0.1
done
$TMUX2 kill-server 2>/dev/null

# A syntax error: no command of the file runs, and there is one cause.
printf '%s\n' \
	'set -g @one 1' \
	'foo bar' \
	'set -g @two 2' >"$OUT/conf2" || fail "write conf2 failed"
$TEST_TMUX -f "$OUT/conf2" -Ltest new-session -d -s main -x 80 -y 24 cat || fail "new-session failed"
want "syntax error, no commands" "$($TMUX show-options -g @one 2>&1)" "invalid option: @one"
$TMUX2 new-session -d -x 80 -y 24 -n first "sleep 100" || fail "outer new-session failed"
attach c 1
got=$(lines c 1 "unknown command: foo")
want "syntax error cause" "${got%%  *}" "$OUT/conf2:2: unknown command: foo"

exit 0
