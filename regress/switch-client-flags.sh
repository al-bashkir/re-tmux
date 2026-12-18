#!/bin/sh

# switch-client: -t switches the session (and window and pane), -n and -p go
# to the next and previous session in the order of -O, -l to the last session,
# -r toggles read-only, -T sets the key table, -E does not update the
# environment of the session, and -Z keeps a zoomed window zoomed. A bad
# target, table, sort order or client gives the error of the command.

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

# state: the session, read-only flag, key table and last session of the client.
state()
{
	$TMUX list-clients -F '#{session_name}|#{client_readonly}|#{client_key_table}|#{client_last_session}'
}

# sw ARGS...: switch-client for the client.
sw() { $TMUX switch-client -c "$C" "$@" || fail "switch-client $* failed"; }

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s2 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s3 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX split-window -d -t s3: sleep 100 || fail "split-window failed"
$TMUX set -g update-environment FOO || fail "set update-environment failed"

$TMUX2 new-session -d -x 80 -y 24 "env FOO=one TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')
want "start" "$(state)" "s1|0|root|"

# -l with no last session is an error; the client stays.
want "-l" "$(err switch-client -l)" "can't find last session"
want "-l state" "$(state)" "s1|0|root|"

# -n and -p, in the order of the names, and they wrap around.
sw -n
want "-n" "$(state)" "s2|0|root|s1"
sw -p
want "-p" "$(state)" "s1|0|root|s2"
sw -p
want "-p wraps" "$(state)" "s3|0|root|s1"
sw -n
want "-n wraps" "$(state)" "s1|0|root|s3"
sw -O name -n
want "-O name -n" "$(state)" "s2|0|root|s1"
sw -O name -p
want "-O name -p" "$(state)" "s1|0|root|s2"
want "-O bogus" "$(err switch-client -c "$C" -O bogus -n)" "invalid sort order"

# -l goes back; -t switches; without -c the best client is used.
sw -t s3
want "-t" "$(state)" "s3|0|root|s1"
sw -l
want "-l back" "$(state)" "s1|0|root|s3"
$TMUX switch-client -l || fail "switch-client -l with no -c failed"
want "-l no -c" "$(state)" "s3|0|root|s1"
$TMUX switch-client -t s2 || fail "switch-client -t with no -c failed"
want "-t no -c" "$(state)" "s2|0|root|s3"

# -r toggles read-only (and the size is ignored).
sw -r -t s2
want "-r" "$(state)" "s2|1|root|s3"
want "-r flags" "$($TMUX list-clients -F '#{client_flags}')" "attached,focused,ignore-size,read-only,UTF-8"
sw -r -t s2
want "-r again" "$(state)" "s2|0|root|s3"
sw -t s1 -r
want "-t -r" "$(state)" "s1|1|root|s2"
sw -r -t s1
want "-r off" "$(state)" "s1|0|root|s2"

# -T sets the key table; it must exist.
sw -T prefix -t s1
want "-T prefix" "$(state)" "s1|0|prefix|s2"
sw -T root -t s1
want "-T root" "$(state)" "s1|0|root|s2"
want "-T bad" "$(err switch-client -c "$C" -t s1 -T mytable)" "table mytable doesn't exist"
want "-T bad state" "$(state)" "s1|0|root|s2"

# -E: the environment of the session is not updated, and it is without -E.
want "env s1" "$($TMUX show-environment -t s1 FOO)" FOO=one
$TMUX new-session -d -s s4 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s5 -x 80 -y 24 sleep 100 || fail "new-session failed"
sw -E -t s4
want "-E" "$($TMUX show-environment -t s4 FOO 2>&1)" "-FOO"
sw -t s5
want "no -E" "$($TMUX show-environment -t s5 FOO)" FOO=one

# -Z: a zoomed window stays zoomed with -Z, and the pane selected with -t is
# the active pane; without -Z, selecting a pane unzooms the window.
$TMUX resize-pane -Z -t s3:0.0 || fail "resize-pane -Z failed"
want "zoomed" "$($TMUX display-message -p -t s3: '#{window_zoomed_flag}:#{pane_index}')" 1:0
sw -Z -t s3:0.1
want "-Z" "$($TMUX display-message -p -t s3: '#{window_zoomed_flag}:#{pane_index}')" 1:1
sw -t s3:0.0
want "no -Z" "$($TMUX display-message -p -t s3: '#{window_zoomed_flag}:#{pane_index}')" 0:0
want "bad window" "$(err switch-client -c "$C" -t s3:9)" "can't find window: 9"
want "bad pane" "$(err switch-client -c "$C" -t s3:0.9)" "can't find pane: 9"

# Errors.
want "bad session" "$(err switch-client -c "$C" -t nosuch)" "can't find session: nosuch"
want "bad client" "$(err switch-client -c nosuch -t s1)" "can't find client: nosuch"
want "bad flag" "$(err switch-client -x)" "command switch-client: unknown flag -x"
want "argument" "$(err switch-client extra)" "command switch-client: too many arguments (need at most 0)"
want "no -c value" "$(err switch-client -c)" "command switch-client: -c expects an argument"

exit 0
