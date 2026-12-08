#!/bin/sh

# new-session: the names (-s, -n, -t) and their errors, a duplicate session,
# -t with a session or a new group name, -P and -F, -e, -c, the size (-x, -y
# and default-size) and -A with an existing session (attach). The command
# keeps working with no client (-d is implied). A client with a terminal gets
# the new session (-f sets its flags and -E does not update the environment
# of the session), a client that has a session moves to the new one (its last
# session is the old one), and a client in a pane of the server is nested and
# gets the warning. has-session finds a session or fails.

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

# sessions: the names of the sessions.
sessions() { $TMUX list-sessions -F '#{session_name}' | sort | tr '\n' ' '; }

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

BAD=$(printf '\200')

# Names and errors.
$TMUX new-session -d -s a -x 100 -y 30 sleep 100 || fail "new-session failed"
want "name" "$(sessions)" "a "
want "duplicate" "$(err new-session -d -s a)" "duplicate session: a"
want "bad -s" "$(err new-session -d -s "x${BAD}y")" "invalid session name: x${BAD}y"
want "bad -n" "$(err new-session -d -s w -n "x${BAD}y")" "invalid window name: x${BAD}y"
want "bad -t" "$(err new-session -d -s w -t "x${BAD}y")" "invalid session group name: x${BAD}y"
want "-t -n" "$(err new-session -d -s w -t a -n x)" "command or window name given with target"
want "-t command" "$(err new-session -d -s w -t a sleep 1)" "command or window name given with target"
want "bad flag" "$(err new-session -z)" "command new-session: unknown flag -z"
want "after errors" "$(sessions)" "a "

# -n is a format; -P and -F print the new session.
want "-P" "$($TMUX new-session -d -P -s p1 -n '#{session_name}n' sleep 100)" "p1:"
want "-n" "$($TMUX list-windows -t p1 -F '#{window_name}')" "n"
want "-P -F" "$($TMUX new-session -d -P -F '#{session_name}/#{window_name}/#{window_index}' -s p2 -n w2 sleep 100)" "p2/w2/0"
out=$($TMUX new-session -d -P sleep 100)
case $out in
[0-9]*:) ;;
*) fail "no name: got '$out'" ;;
esac
want "no name" "$($TMUX has-session -t "${out%:}" && echo yes)" yes

# -e, -c, the size.
$TMUX new-session -d -s e1 -e FOO=one -e BAR=two sleep 100 || fail "new-session -e failed"
want "-e" "$($TMUX show-environment -t e1 FOO)|$($TMUX show-environment -t e1 BAR)" "FOO=one|BAR=two"
$TMUX new-session -d -s c1 -c /tmp sleep 100 || fail "new-session -c failed"
want "-c" "$($TMUX display-message -p -t c1: '#{session_path}')" /tmp
$TMUX new-session -d -s c2 -c '/tmp/#{session_name}x' sleep 100 || fail "new-session -c format failed"
want "-c format" "$($TMUX display-message -p -t c2: '#{session_path}')" "/tmp/x"
$TMUX new-session -d -s z1 -x 100 -y 30 sleep 100 || fail "new-session -x -y failed"
want "size" "$($TMUX display-message -p -t z1: '#{window_width}x#{window_height}')" 100x30
$TMUX new-session -d -s z2 -x - -y - sleep 100 || fail "new-session -x - -y - failed"
want "size -" "$($TMUX display-message -p -t z2: '#{window_width}x#{window_height}')" 80x24
$TMUX new-session -d -s z3 -x 50 sleep 100 || fail "new-session -x failed"
want "size -x" "$($TMUX display-message -p -t z3: '#{window_width}x#{window_height}')" 50x24
$TMUX new-session -d -s z4 -y 20 sleep 100 || fail "new-session -y failed"
want "size -y" "$($TMUX display-message -p -t z4: '#{window_width}x#{window_height}')" 80x20
$TMUX set -g default-size 90x40 || fail "set default-size failed"
$TMUX new-session -d -s z5 sleep 100 || fail "new-session failed"
want "default-size" "$($TMUX display-message -p -t z5: '#{window_width}x#{window_height}')" 90x40
$TMUX new-session -d -s z6 -x 60 sleep 100 || fail "new-session failed"
want "default-size -x" "$($TMUX display-message -p -t z6: '#{window_width}x#{window_height}')" 60x40
$TMUX set -gu default-size || fail "set -u failed"

# -t: a group of a session, or a new group with a name.
$TMUX new-session -d -s g1 -t a || fail "new-session -t failed"
want "-t group" "$($TMUX list-sessions -F '#{session_name}:#{session_group}:#{session_grouped}' -f '#{==:#{session_name},g1}')" "g1:a:1"
want "-t group a" "$($TMUX display-message -p -t a: '#{session_group}:#{session_group_size}')" "a:2"
$TMUX new-session -d -s g2 -t g1 || fail "new-session -t g1 failed"
want "-t group g1" "$($TMUX display-message -p -t g2: '#{session_group}:#{session_group_size}')" "a:3"
$TMUX new-session -d -t newgroup || fail "new-session -t newgroup failed"
want "-t new group" "$($TMUX list-sessions -F '#{session_group}' -f '#{==:#{session_group},newgroup}')" "newgroup"
want "-t new group size" "$($TMUX list-sessions -F '#{session_name}' -f '#{==:#{session_group},newgroup}' | wc -l | tr -d ' ')" 1
$TMUX new-session -d -s g3 -t newgroup || fail "new-session -t newgroup again failed"
want "-t new group again" "$($TMUX list-sessions -F '#{session_name}' -f '#{==:#{session_group},newgroup}' | wc -l | tr -d ' ')" 2

# has-session.
$TMUX has-session -t a || fail "has-session -t a failed"
$TMUX has-session || fail "has-session failed"
want "has-session" "$(err has-session -t nosuch)" "can't find session: nosuch"

# -A with a session that is there: attach (no terminal).
want "-A" "$(err new-session -A -s a)" "open terminal failed: not a terminal"
want "-A -d" "$(err new-session -A -d -s a)" "open terminal failed: not a terminal"
want "-A sessions" "$(sessions | wc -w | tr -d ' ')" "$($TMUX list-sessions | wc -l | tr -d ' ')"
# -A with a name that is not there makes it.
$TMUX new-session -A -d -s newa sleep 100 || fail "new-session -A -d failed"
want "-A new" "$($TMUX has-session -t newa && echo yes)" yes

# Clients with a terminal, in windows of the outer server.
$TMUX kill-server
n=0
until ! $TMUX list-sessions >/dev/null 2>&1; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the server did not stop"
	sleep 0.1
done
$TMUX2 new-session -d -s o -x 80 -y 24 -n o sleep 100 || fail "outer new-session failed"
$TMUX start-server \; set -g update-environment FOO \; set -g exit-empty off \; set -g default-command sh ||
	fail "start-server failed"
$TMUX bind -n F5 new-session -s moved || fail "bind F5 failed"
$TMUX bind -n F6 new-session -d -s kept || fail "bind F6 failed"

$TMUX2 new-window -d -n a "env FOO=one TERM=xterm-256color $TMUX new-session -s ta; sleep 100" ||
	fail "outer window a failed"
clients 1
want "client" "$($TMUX list-clients -F '#{client_flags}|#{session_name}|#{window_width}x#{window_height}')" "attached,focused,UTF-8|ta|80x23"
want "environment" "$($TMUX show-environment -t ta FOO)" FOO=one
$TMUX2 new-window -d -n b "env FOO=two TERM=xterm-256color $TMUX new-session -E -f ignore-size -s tb; sleep 100" ||
	fail "outer window b failed"
clients 2
want "-f" "$($TMUX list-clients -F '#{client_flags}' -f '#{==:#{session_name},tb}')" "attached,focused,ignore-size,UTF-8"
want "-E" "$($TMUX show-environment -t tb FOO 2>&1)" "unknown variable: FOO"

# A client that has a session moves to the new session; with -d it stays.
$TMUX2 send-keys -t o:a F6 || fail "send-keys failed"
n=0
until $TMUX has-session -t kept 2>/dev/null; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no session kept"
	sleep 0.1
done
want "-d" "$($TMUX list-clients -F '#{session_name}|#{client_last_session}' -f '#{==:#{session_name},ta}')" "ta|"
$TMUX2 send-keys -t o:a F5 || fail "send-keys failed"
n=0
until [ "$($TMUX list-clients -F '#{session_name}|#{client_last_session}' -f '#{==:#{client_last_session},ta}')" = "moved|ta" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not move: $($TMUX list-clients -F '#{session_name}|#{client_last_session}' | tr '\n' ' ')"
	sleep 0.1
done
want "moved environment" "$($TMUX show-environment -t moved FOO)" FOO=one

# -A with a session that is there: the client attaches (-D detaches the others).
$TMUX2 new-window -d -n c "env FOO=three TERM=xterm-256color $TMUX new-session -A -D -s tb; sleep 100" ||
	fail "outer window c failed"
n=0
until [ "$($TMUX list-clients -F '#{session_name}' -f '#{==:#{session_name},tb}' | wc -l | tr -d ' ')" -eq 1 ] &&
	[ "$($TMUX list-clients | wc -l | tr -d ' ')" -eq 2 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "-A -D: $($TMUX list-clients -F '#{session_name}' | tr '\n' ' ')"
	sleep 0.1
done
want "-A -D" "$($TMUX list-clients -F '#{session_name}' | sort | tr '\n' ' ')" "moved tb "

# A client in a pane of the server is nested, and gets the warning.
$TMUX new-window -d -t moved: -n nested "$TMUX new-session -s q 2>&1; sleep 100" || fail "new-window failed"
n=0
until $TMUX capture-pane -p -t moved:nested | grep -q 'sessions should be nested with care, unset \$TMUX to force'; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no warning in the pane: '$($TMUX capture-pane -p -t moved:nested)'"
	sleep 0.1
done
want "nested" "$($TMUX has-session -t q 2>&1)" "can't find session: q"

exit 0
