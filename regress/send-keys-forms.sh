#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 takes a repeat count above 1000.

# send-keys: a key name, the characters of a string (-l, or a word that is not
# a key name), a byte in hexadecimal (-H, as strtol reads it), the repeat count
# (-N, with a format and with the errors), and send-prefix (the prefix and, with
# -2, the second prefix). In a mode, send-keys -X runs a command of the mode,
# the key goes to the key table of the mode, and -X and -M give an error where
# there is no mode and no mouse. A read-only client cannot send keys (see
# send-keys-readonly-issuer.sh).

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

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# ok ARGS...: a command that must work and print nothing.
ok()
{
	out=$($TMUX "$@" 2>&1) || fail "$*: failed: $out"
	[ -z "$out" ] || fail "$*: printed '$out'"
}

# log WHAT WANT: wait for the pane to show WANT (cat -v of the keys it got),
# and then check that nothing more comes.
log()
{
	n=0
	while [ "$(cat "$OUT/log")" != "$2" ]; do
		n=$((n + 1))
		[ $n -lt 100 ] || fail "$1: got '$(cat "$OUT/log")', want '$2'"
		sleep 0.1
	done
	sleep 0.2
	want "$1 (later)" "$(cat "$OUT/log")" "$2"
}

# send WHAT WANT ARGS...: send-keys ARGS and check what the pane gets.
send()
{
	what=$1
	want=$2
	shift 2
	: >"$OUT/log"
	ok send-keys -t s "$@"
	log "$what" "$want"
}

# The pane shows each byte it gets as the characters of cat -v (and no echo).
$TMUX new-session -d -s s -x 80 -y 24 \
	"stty raw -echo; exec cat -v >>$OUT/log" || fail "new-session failed"
n=0
while [ "$($TMUX display-message -p -t s '#{pane_current_command}')" != cat ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no cat"
	sleep 0.1
done

send "keys and strings" "ab" a b
send "name of a key" "^A" C-a
send "key with a modifier" "^[a" M-a
send "enter" "^M" Enter
send "-l" "C-a" -l C-a
send "-l and a key" "aEnter" -l a Enter
send "word that is not a key" "hello" hello
send "UTF-8" "M-CM-)" é
send "-l UTF-8" "M-CM-)" -l é
send "space" "a b" a Space b
send "two strings" "xy" x y

# -H: a number in hexadecimal that strtol reads (0x, a sign and spaces are
# allowed), up to 0xff, and nothing else.
send "-H" "AB" -H 41 42
send "-H 0x" "C" -H 0x43
send "-H space" "D" -H ' 44'
send "-H plus" "E" -H +45
send "-H zero" "^@" -H 0
send "-H ff" "M-^?" -H ff
send "-H 100" "" -H 100
send "-H -1" "" -H -- -1
send "-H junk" "" -H 4g
send "-H 0xg" "" -H 0xg
send "-H name" "" -H zz
send "-H empty" "" -H ''
send "-H mixed" "AB" -H 41 zz 42

# -N: the string is sent more than once, in the order of the strings.
send "-N" "aaa" -N 3 a
send "-N two strings" "abab" -N 2 a b
send "-N key" "^A^A" -N 2 C-a
send "-N format" "aa" -N '#{?#{==:1,1},2,3}' a
want "-N 0" "$(err send-keys -t s -N 0 a)" "repeat count too small"
want "-N text" "$(err send-keys -t s -N x a)" "repeat count invalid"
want "-N large" "$(err send-keys -t s -N 4294967296 a)" "repeat count too large"
# The most is 1000, in a mode and out of one.
want "-N 1001" "$(err send-keys -t s -N 1001 a)" "repeat count too large"
want "-N 1001 -X" "$(err send-keys -t s -N 1001 -X cancel)" "repeat count too large"
ok send-keys -t s -N 1000 -R

# send-prefix.
: >"$OUT/log"
ok send-prefix -t s
log "send-prefix" "^B"
ok send-prefix -t s
log "send-prefix again" "^B^B"
$TMUX set -g prefix2 C-a || fail "prefix2"
: >"$OUT/log"
ok send-prefix -2 -t s
log "send-prefix -2" "^A"
$TMUX set -g prefix C-x || fail "prefix"
: >"$OUT/log"
ok send-prefix -t s
log "send-prefix with another prefix" "^X"
$TMUX set -g prefix None || fail "prefix"
want "usage" "$(err send-prefix -t s a)" "command send-prefix: too many arguments (need at most 0)"

# -R resets the state of the pane and sends nothing.
send "-R" "" -R
send "-R and keys" "a" -R a
send "-N and -R" "" -N 2 -R

# No mode, no mouse.
want "-X" "$(err send-keys -t s -X cancel)" "not in a mode"
want "-X -N" "$(err send-keys -t s -X -N 2 cancel)" "not in a mode"
want "-M" "$(err send-keys -t s -M)" "no mouse target"
want "-N 0 with no keys" "$(err send-keys -t s -N 0)" "repeat count too small"

# In copy mode: -X runs the command, -N sets the prefix of the mode, and a key goes
# to the key table of the mode (q cancels the mode) and not to the pane.
: >"$OUT/log"
ok copy-mode -t s
want "mode" "$($TMUX display-message -p -t s '#{pane_in_mode}')" 1
ok send-keys -t s -X history-top
ok send-keys -t s -X -N 2 cursor-down
want "cursor" "$($TMUX display-message -p -t s '#{copy_cursor_y}')" 2
ok send-keys -t s -N 3 -X cursor-down
want "cursor 2" "$($TMUX display-message -p -t s '#{copy_cursor_y}')" 5
ok send-keys -t s -N 2
want "-N with no keys" "$($TMUX display-message -p -t s '#{pane_in_mode}')" 1
ok send-keys -t s -X nosuchcommand
ok send-keys -t s q
want "key table" "$($TMUX display-message -p -t s '#{pane_in_mode}')" 0
want "key table log" "$(cat "$OUT/log")" ""
ok copy-mode -t s
ok send-keys -t s a
want "key not bound" "$($TMUX display-message -p -t s '#{pane_in_mode}')" 1
want "key not bound log" "$(cat "$OUT/log")" ""
ok send-keys -t s -X cancel
want "cancel" "$($TMUX display-message -p -t s '#{pane_in_mode}')" 0

# The key of the client goes on with -K and with no keys.
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach" ||
	fail "outer"
n=0
while [ -z "$($TMUX list-clients -F '#{client_name}' 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no client"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')
$TMUX bind -n F5 'send-keys -t s x' || fail "bind F5"
$TMUX bind -n F6 'send-keys' || fail "bind F6"
: >"$OUT/log"
ok send-keys -K -c "$C" F5
log "-K" "x"
: >"$OUT/log"
# A key that the client gets (typed in the outer pane) goes to the pane with send-keys.
$TMUX2 send-keys F6 || fail "outer send-keys"
log "no keys" "^[[17~"
: >"$OUT/log"
ok send-keys -K -c "$C" -N 2 F5 F5
log "-K -N" "xxxx"
ok send-keys -K -c "$C" -t s -N 2
log "-K -N no keys" "xxxx"

exit 0
