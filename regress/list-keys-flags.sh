#!/bin/sh

# list-keys: -T (one table), a key argument, -N (the notes of the prefix and
# root tables) with -a and -P, -1, -F, -O and the errors (a key that is not a
# key, a key without a binding, a table that does not exist). The tables and
# the keys are made here, so the default bindings do not matter.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# run ARGS...: the output of a command that must work, lines joined by "|".
run()
{
	out=$($TMUX "$@" 2>&1) || fail "$*: failed: $out"
	[ -z "$out" ] || printf '%s\n' "$out" | tr '\n' '|'
}

# notes ARGS...: the lines of list-keys for the keys F9, F10 and F11, with each
# run of spaces cut to one (the width of the columns depends on all the keys).
notes()
{
	out=$($TMUX list-keys "$@" 2>&1) || fail "list-keys $*: failed: $out"
	printf '%s\n' "$out" | grep -E ' F(9|10|11) ' | tr -s ' ' | tr '\n' '|'
}

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

$TMUX new-session -d -s a -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX bind-key -T mytab a display-message one || fail "bind-key failed"
$TMUX bind-key -T mytab -r b display-message two || fail "bind-key failed"
$TMUX bind-key -T mytab -N 'the c note' C-c display-message three || fail "bind-key failed"
$TMUX bind-key -T other x display-message four || fail "bind-key failed"

# A table, all its keys, in the order of the keys (the repeat flag shows as -r).
want "-T" "$(run list-keys -T mytab -F '#{key_string}')" "a|b|C-c|"
want "-T default" "$(run list-keys -T mytab)" \
	"bind-key    -T mytab a   display-message one|bind-key -r -T mytab b   display-message two|bind-key    -T mytab C-c display-message three|"
want "-T -O name" "$(run list-keys -T mytab -O name -F '#{key_string}')" "a|b|C-c|"
want "-T other" "$(run list-keys -T other)" "bind-key  -T other x display-message four|"

# One key.
want "key" "$(run list-keys -T mytab a)" "bind-key  -T mytab a display-message one|"
want "key -F" "$(run list-keys -T mytab -F '#{key_table} #{key_string} #{key_command}' b)" \
	"mytab b display-message two|"
want "key note" "$(run list-keys -T mytab -F '[#{key_note}]' C-c)" "[the c note]|"
want "no note" "$(run list-keys -T mytab -F '[#{key_note}]' a)" "[]|"
want "-1" "$(run list-keys -1 -T mytab -F '#{key_string}')" "a|"

# Notes: the prefix table and then the root table. A binding with no note is not shown
# (with -a it is).
$TMUX bind-key -N 'prefix note' F9 display-message p || fail "bind-key failed"
$TMUX bind-key -n -N 'root note' F10 display-message r || fail "bind-key failed"
$TMUX bind-key -n F11 display-message nonote || fail "bind-key failed"
want "-N" "$(notes -N)" "C-b F9 prefix note|C-b F10 root note|"
want "-N -P" "$(notes -N -P PFX)" "PFX F9 prefix note|PFX F10 root note|"
want "-N -a" "$(notes -N -a)" "C-b F9 prefix note|C-b F10 root note|C-b F11 display-message nonote|"
want "-N -T" "$(run list-keys -N -T mytab)" "C-b C-c the c note|"
want "-N key" "$(run list-keys -N F10)" "C-b F10 root note|"
$TMUX set-option -g prefix None || fail "set-option failed"
want "-N prefix none" "$(run list-keys -N F9)" " F9 prefix note|"
want "-N prefix none -P" "$(run list-keys -N -P X F9)" "X F9 prefix note|"

# Errors.
want "invalid key" "$(err list-keys -T mytab nosuchkey)" "invalid key: nosuchkey"
want "no binding" "$(err list-keys -T mytab F12)" "unknown key: F12"
want "no binding in table" "$(err list-keys -T other a)" "unknown key: a"
want "no table" "$(err list-keys -T nosuch)" "table nosuch doesn't exist"
want "bad order" "$(err list-keys -O bogus)" "invalid sort order"
want "arguments" "$(err list-keys a b)" "command list-keys: too many arguments (need at most 1)"

exit 0
