#!/bin/sh

# bind-key: the command is a list of arguments, one string with more than one
# command, or a block in braces; the key goes in the prefix table, in the root
# table with -n or in the table of -T; -r and -N set the repeat flag and the
# note, and a key with no command only changes the note and the flag of a key
# that is bound. A bad key, a command that does not parse and a wrong number
# of arguments give the error of the command, and nothing is bound.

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

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

# The command as arguments.
ok bind-key -T t a display-message one
want "arguments" "$($TMUX list-keys -T t a)" "bind-key  -T t a display-message one"

# The command as one string: more than one command, and quotes.
ok bind-key -T t b 'display-message one ; display-message "two three"'
want "string" "$($TMUX list-keys -T t b)" \
	'bind-key  -T t b display-message one \; display-message "two three"'

# The command as a block.
echo 'bind-key -T t d { display-message x ; display-message y }' >"$OUT/block.conf"
ok source-file "$OUT/block.conf"
want "block" "$($TMUX list-keys -T t d)" \
	"bind-key  -T t d display-message x \\; display-message y"
want "block in a string" "$(err bind-key -T t l '{ display-message x }')" "syntax error"
want "no block" "$(err list-keys -T t l)" "unknown key: l"

# The arguments with a ; word make two commands.
ok bind-key -T t e display-message one '\;' display-message two
want "semicolon" "$($TMUX list-keys -T t e)" \
	"bind-key  -T t e display-message one \\; display-message two"

# The table: the prefix table with no flag, the root table with -n, -T first.
ok bind-key f display-message f
want "prefix" "$($TMUX list-keys -T prefix f)" "bind-key  -T prefix f display-message f"
ok bind-key -n F7 display-message f7
want "root" "$($TMUX list-keys -T root F7)" "bind-key  -T root F7 display-message f7"
ok bind-key -n -T t g display-message g
want "-T and -n" "$($TMUX list-keys -T t g)" "bind-key  -T t g display-message g"
want "-T and -n root" "$(err list-keys -T root g)" "unknown key: g"

# A key binds again: the new command replaces the old one.
ok bind-key -T t a display-message two
want "again" "$($TMUX list-keys -T t a)" "bind-key  -T t a display-message two"

# -r, and -N (shown by list-keys -N for the prefix table).
ok bind-key -r -T t h display-message h
want "-r" "$($TMUX list-keys -T t h)" "bind-key -r -T t h display-message h"
ok bind-key -N 'a note' i display-message i
want "-N" "$($TMUX list-keys -N -T prefix i)" "C-b i a note"

# No command: the key must be bound to change it, and nothing is made.
ok bind-key -T t h
want "key only" "$($TMUX list-keys -T t h)" "bind-key -r -T t h display-message h"
ok bind-key -T t j
want "key only, no key" "$(err list-keys -T t j)" "unknown key: j"
ok bind-key -T t -r a
want "key only -r" "$($TMUX list-keys -T t a)" "bind-key -r -T t a display-message two"
ok bind-key -T newtab k
want "key only, empty table" "$($TMUX list-keys -T newtab 2>&1)" ""

# The errors.
want "bad key" "$(err bind-key -T t NoSuchKey display-message x)" "unknown key: NoSuchKey"
want "no key" "$(err bind-key)" "command bind-key: too few arguments (need at least 1)"
want "flag" "$(err bind-key -x a b)" "command bind-key: unknown flag -x"
want "-T value" "$(err bind-key -T)" "command bind-key: -T expects an argument"
want "unknown command" "$(err bind-key -T t m 'nosuchcmd x')" "unknown command: nosuchcmd"
want "unknown command 2" "$(err bind-key -T t m nosuchcmd x)" "unknown command: nosuchcmd"
want "bad flag" "$(err bind-key -T t m display-message -Q x)" \
	"command display-message: unknown flag -Q"
want "bad string" "$(err bind-key -T t m 'display-message }')" "syntax error"
want "bad string 2" "$(err bind-key -T t m 'display-message -p a ; if')" \
	"command if-shell: too few arguments (need at least 2)"
want "nothing bound" "$(err list-keys -T t m)" "unknown key: m"

exit 0
