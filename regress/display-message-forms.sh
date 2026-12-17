#!/bin/sh

# display-message: the message from an argument or -F (and the error when both
# are given), -p, -t, -l, -a, -j, -v, the default format, the errors of -d, the
# message of a control client (%message), the message in the status line of a
# client, and the message with no client (it goes to the log).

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

# run ARGS...: the output of a command that must work.
run()
{
	out=$($TMUX "$@" 2>&1) || fail "$*: failed: $out"
	echo "$out"
}

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

$TMUX new-session -d -s a -n w0 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX split-window -d -t a:w0 sleep 100 || fail "split-window failed"

# The message: an argument, or -F.
want "argument" "$(run display-message -p '#{session_name}.#{pane_index}')" "a.0"
want "-F" "$(run display-message -p -F '#{window_name}')" "w0"
want "-F and argument" "$(err display-message -p -F x y)" "only one of -F or argument must be given"
want "-t" "$(run display-message -p -t a:w0.0 '#{pane_id}')" "%0"
want "-t other" "$(run display-message -p -t a:w0.1 '#{pane_id}')" "%1"
want "empty" "$(run display-message -p '')" ""

# The default format (the time is cut out).
want "default" "$(run display-message -p | sed -e 's/ - (.*)$/ - (T)/')" \
	"[a] 0:w0, current pane 0 - (T)"

# -l does not expand the message; the time formats are expanded without -l.
want "-l" "$(run display-message -p -l '#{pane_id} %Y')" '#{pane_id} %Y'
year=$(date +%Y)
want "time" "$(run display-message -p '%Y')" "$year"

# -a lists the formats.
want "-a" "$(run display-message -p -a | grep -E '^(session_name|pane_id)=' | tr '\n' ' ')" \
	"pane_id=%0 session_name=a "

# -j makes json of the message.
want "-j" "$(run display-message -p -j '{"a": {"b": "c"}}')" '{"a":{"b":"c"}}'
want "-j number" "$(run display-message -p -j '{"a": 1}')" '{"a":1}'
want "-j error" "$(err display-message -p -j x)" "tokenization error: x"
want "-j error key" "$(err display-message -p -j '{')" "invalid key: {"

# -d: the delay must be a number from 0 to 4294967295.
want "-d invalid" "$(err display-message -p -d x y)" "delay invalid"
want "-d small" "$(err display-message -p -d -1 y)" "delay too small"
want "-d large" "$(err display-message -p -d 4294967296 y)" "delay too large"
want "-d ok" "$(run display-message -p -d 0 ok)" "ok"

# -v: the format log lines go before the message.
verbose=$(run display-message -p -v '#{session_name}')
case "$verbose" in
*"#{session_name}"*) ;;
*) fail "-v: got '$verbose'" ;;
esac
case "$verbose" in
*a) ;;
*) fail "-v: the message is not last: '$verbose'" ;;
esac

# With no client the message goes to the log (a hook has no client).
$TMUX set-hook -g window-linked 'display-message "from the hook"' || fail "set-hook failed"
$TMUX new-window -d -t a: sleep 100 || fail "new-window failed"
n=0
while ! $TMUX show-messages 2>&1 | grep -q 'message: from the hook'; do
	n=$((n + 1))
	[ $n -lt 50 ] || fail "no message in the log"
	sleep 0.1
done

# A client that is not a control client shows the message in its status line, and
# keeps it until a key with -d 0. The message is also in the log, with the name of
# the client.
$TMUX2 new-session -d -x 80 -y 24 "env TERM=screen $TMUX attach-session -t a" || fail "outer failed"
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no client"
	sleep 0.1
done
client=$($TMUX list-clients -F '#{client_name}')
$TMUX display-message -c "$client" -d 0 'status line text' || fail "display-message -c failed"
n=0
while ! $TMUX2 capture-pane -p | grep -q 'status line text'; do
	n=$((n + 1))
	[ $n -lt 50 ] || fail "the message is not in the status line"
	sleep 0.1
done
$TMUX show-messages | grep -q "$client message: status line text" || fail "no message in the log"

# A control client gets %message.
out=$(printf 'display-message hello\n' | $TMUX -C attach-session -t a 2>&1)
case "$out" in
*"%message hello"*) ;;
*) fail "control client: got '$out'" ;;
esac

exit 0
