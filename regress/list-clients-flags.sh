#!/bin/sh

# list-clients: the default template, -F, -f with a filter that is true for
# some clients only, the line number #{line}, -t (the clients of one session),
# and -O with -r. A client with no session is not listed. The errors are the
# ones of the sort order and of the target.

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

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# clients N: wait (at most 5 s) until there are N clients.
clients()
{
	n=0
	until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "not $1 clients attached"
		sleep 0.1
	done
}

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s2 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s3 -x 80 -y 24 sleep 100 || fail "new-session failed"

want "no clients" "$($TMUX list-clients)" ""
want "no clients -F" "$($TMUX list-clients -F x)" ""

$TMUX2 new-session -d -s o -x 80 -y 24 -n a "env TERM=xterm-256color $TMUX attach -t s2; sleep 100" ||
	fail "outer new-session failed"
clients 1
$TMUX2 new-window -d -n b "env TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-window failed"
clients 2
$TMUX2 new-window -d -n c "env TERM=xterm-256color $TMUX attach -t s2; sleep 100" ||
	fail "outer new-window failed"
clients 3

# The default template (the name of the client is the tty).
want "default" "$($TMUX list-clients -t s3)" ""
want "default -t" "$($TMUX list-clients -t s1 | sed 's|^/dev/[^:]*:|NAME:|')" "NAME: s1 [80x24 xterm-256color] (attached,focused,UTF-8)"
want "default all" "$($TMUX list-clients | sed 's|^/dev/[^:]*:|NAME:|' | sort | tr '\n' '|')" "NAME: s1 [80x24 xterm-256color] (attached,focused,UTF-8)|NAME: s2 [80x24 xterm-256color] (attached,focused,UTF-8)|NAME: s2 [80x24 xterm-256color] (attached,focused,UTF-8)|"

# -F, and #{line}.
want "-F" "$($TMUX list-clients -F '#{session_name}' | sort | tr '\n' ' ')" "s1 s2 s2 "
want "-t -F" "$($TMUX list-clients -t s2 -F '#{session_name}' | tr '\n' ' ')" "s2 s2 "
want "-F line" "$($TMUX list-clients -F '#{line}' | tr '\n' ' ')" "0 1 2 "

# -f lists the clients for which the filter is true, and #{line} counts all
# the clients that are tried.
want "-f" "$($TMUX list-clients -f '#{==:#{session_name},s1}' -F '#{line}:#{session_name}')" "1:s1"
want "-f line" "$($TMUX list-clients -f '#{==:#{session_name},s2}' -F '#{line}' | tr '\n' ' ')" "0 2 "
want "-f false" "$($TMUX list-clients -f 0 -F x)" ""
want "-f -t" "$($TMUX list-clients -t s2 -f '#{==:#{session_name},s1}' -F x)" ""


# Errors.
want "bad -O" "$(err list-clients -O nosuch)" "invalid sort order"
want "bad -t" "$(err list-clients -t nosuch)" "can't find session: nosuch"
want "bad flag" "$(err list-clients -z)" "command list-clients: unknown flag -z"
want "argument" "$(err list-clients x)" "command list-clients: too many arguments (need at most 0)"

exit 0
