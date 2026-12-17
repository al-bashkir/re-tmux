#!/bin/sh

# unbind-key: a key of the prefix table, of another table with -T, or of the
# root table with -n; -q hides the errors for a key or table that is not
# there; -a removes the whole table (a table with no key does not exist
# any more), and with no -T it is the prefix table. A key with -a, a
# missing key, a bad key or table and a wrong number of arguments give the
# error of the command.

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

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# ok ARGS...: a command that must work and print nothing.
ok()
{
	out=$($TMUX "$@" 2>&1) || fail "$*: failed: $out"
	[ -z "$out" ] || fail "$*: printed '$out'"
}

# count TABLE: the number of keys of the table (0 if it does not exist).
count() { $TMUX list-keys -T "$1" 2>/dev/null | wc -l | tr -d ' '; }

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

# The default tables have keys.
[ "$(count prefix)" -gt 50 ] || fail "prefix table: $(count prefix) keys"
[ "$(count root)" -gt 10 ] || fail "root table: $(count root) keys"
copy=$(count copy-mode)
vi=$(count copy-mode-vi)
[ "$copy" -gt 50 ] && [ "$vi" -gt 50 ] || fail "copy tables: $copy $vi keys"

# A key of another table.
ok bind-key -T mytab a display-message a
ok bind-key -T mytab b display-message b
want "keys" "$(count mytab)" 2
ok unbind-key -T mytab a
want "-T" "$($TMUX list-keys -T mytab)" "bind-key  -T mytab b display-message b"
ok unbind-key -T mytab a
ok unbind-key -q -T mytab a
want "no table" "$(err unbind-key -T nosuch a)" "table nosuch doesn't exist"
ok unbind-key -q -T nosuch a
want "no key" "$(err unbind-key -T nosuch)" "missing key"
want "bad key" "$(err unbind-key -T mytab zz)" "unknown key: zz"
want "bad key 2" "$(err unbind-key nosuchkey)" "unknown key: nosuchkey"
ok unbind-key -q nosuchkey

# The root table with -n, the prefix table without it.
ok bind-key -n F5 display-message f5
ok bind-key C-x display-message cx
want "root key" "$($TMUX list-keys -T root F5)" "bind-key  -T root F5 display-message f5"
want "prefix key" "$($TMUX list-keys -T prefix C-x)" "bind-key  -T prefix C-x display-message cx"
ok unbind-key -n F5
want "-n" "$(err list-keys -T root F5)" "unknown key: F5"
ok unbind-key -n F5
ok unbind-key -q -n F5
ok unbind-key -nq F5
ok unbind-key C-x
want "prefix" "$(err list-keys -T prefix C-x)" "unknown key: C-x"
ok unbind-key C-x
ok unbind-key -q C-x

# Arguments.
want "no key" "$(err unbind-key)" "missing key"
want "two keys" "$(err unbind-key a b)" "command unbind-key: too many arguments (need at most 1)"
want "flag" "$(err unbind-key -x)" "command unbind-key: unknown flag -x"
want "-T value" "$(err unbind-key -T)" "command unbind-key: -T expects an argument"

# -a: a key is an error; the table is removed (and then it does not exist).
want "-a with a key" "$(err unbind-key -a -T mytab c)" "key given with -a"
ok unbind-key -a -T mytab
want "table is gone" "$(err list-keys -T mytab)" "table mytab doesn't exist"
want "-a no table" "$(err unbind-key -a -T nosuch)" "table nosuch doesn't exist"
ok unbind-key -aq -T nosuch
ok unbind-key -a -n
want "-a -n" "$(count root)" 0

# -a with no table: the prefix table; the other tables stay.
ok bind-key -T prefix x display-message x
ok bind-key -n y display-message y
ok bind-key -T copy-mode z display-message z
ok unbind-key -a
want "-a prefix" "$(count prefix)" 0
want "-a root" "$(count root)" 1
want "-a other" "$($TMUX list-keys -T copy-mode z)" "bind-key  -T copy-mode z display-message z"
want "-a copy-mode" "$(count copy-mode)" "$((copy + 1))"
want "-a copy-mode-vi" "$(count copy-mode-vi)" "$vi"
want "-a again" "$(err unbind-key -a -T prefix)" "table prefix doesn't exist"

exit 0
