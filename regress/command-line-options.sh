#!/bin/sh

# What the command line gives for options: an option cluster, an option with its argument in
# the same word or in the next word, "--", a lone "-", the first word that is not an option (the
# options after it belong to the command), a missing argument, and an unknown option. The texts
# and the exit status are the ones of tmux 3.8 (the program name aside). No server starts.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM
unset TMUX

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d) || exit 1
trap 'rm -rf "$TMP"' 0 1 15
SOCK="$TMP/sock"

fail()
{
	echo "$*" >&2
	exit 1
}

# norm FILE: the text of FILE without the program name, the indent of the second line of the
# usage and the number of the version.
norm()
{
	sed -e 's/^usage: [^ ]* /usage: /' -e 's/^ *\[/[/' \
		-e 's/^[^ :]*: unknown option/PROG: unknown option/' \
		-e 's/^[^ :]*: option requires/PROG: option requires/' \
		-e 's/^tmux [0-9][0-9.a-z]*$/VERSION/' "$1"
}

USAGE="usage: [-2CDhlNuVv] [-c shell-command] [-f file] [-L socket-name]
[-S socket-path] [-T features] [command [flags]]"
NOSOCK="error connecting to $SOCK (No such file or directory)"

# check STATUS STDOUT STDERR ARGUMENT...: run the program, compare the exit status and the
# two texts.
check()
{
	want_rc=$1 want_out=$2 want_err=$3
	shift 3
	"$TEST_TMUX" "$@" >"$TMP/out" 2>"$TMP/err" </dev/null
	rc=$?
	[ "$rc" = "$want_rc" ] || fail "$*: exit status $rc, want $want_rc: $(cat "$TMP/err")"
	[ "$(norm "$TMP/out")" = "$want_out" ] || fail "$*: stdout: $(norm "$TMP/out")"
	[ "$(norm "$TMP/err")" = "$want_err" ] || fail "$*: stderr: $(norm "$TMP/err")"
}

# A missing argument: the message names the option, then the usage.
for o in L f c S T; do
	check 1 "" "PROG: option requires an argument -- $o
$USAGE" -$o
done
check 1 "" "PROG: option requires an argument -- L
$USAGE" -lL
check 1 "" "PROG: option requires an argument -- S
$USAGE" -uNS
# The next word is the argument, also when it looks like an option.
check 1 "" "$NOSOCK" -S "$SOCK" list-sessions
check 1 "" "error connecting to -V (No such file or directory)" -S -V list-sessions

# An unknown option: the message, then the usage. The letters d and U are in the list of the
# options and have no meaning: the usage only.
check 1 "" "PROG: unknown option -- Z
$USAGE" -Z
check 1 "" "PROG: unknown option -- Z
$USAGE" -lZ
check 1 "" "PROG: unknown option -- Z
$USAGE" -ZV
check 1 "" "PROG: unknown option -- ?
$USAGE" '-?'
check 1 "" "PROG: unknown option -- :
$USAGE" -:
check 1 "" "$USAGE" -d
check 1 "" "$USAGE" -U
# A long option is an unknown option "-".
check 1 "" "PROG: unknown option -- -
$USAGE" --version
check 1 "" "PROG: unknown option -- -
$USAGE" -l --help

# -h and -V end the scan at once: what comes after is not read.
check 0 "$USAGE" "" -h
check 0 "VERSION" "" -V
check 0 "VERSION" "" -VZ
check 0 "VERSION" "" -V extra
check 0 "VERSION" "" -V -Z
check 0 "VERSION" "" -V -L
check 0 "VERSION" "" -V -c
check 0 "VERSION" "" -Vh
check 0 "$USAGE" "" -hV
check 0 "$USAGE" "" -h -V
check 0 "VERSION" "" -q -V
check 0 "VERSION" "" -2V
check 0 "VERSION" "" -lV

# An option with its argument in the same word or in the next word, in a cluster or alone.
check 1 "" "$NOSOCK" -S"$SOCK" list-sessions
check 1 "" "$NOSOCK" -lS"$SOCK" list-sessions
check 1 "" "$NOSOCK" -lS "$SOCK" list-sessions
check 1 "" "$NOSOCK" -S "$TMP/other" -S "$SOCK" list-sessions

# "--" ends the options: the next words are the command, also when they look like an option.
check 1 "" "$NOSOCK" -S "$SOCK" -- list-sessions
check 1 "" "$NOSOCK" -S "$SOCK" -- -V
check 1 "" "$NOSOCK" -S "$SOCK" -l -- -V
# The first word that is not an option ends the options too.
check 1 "" "$NOSOCK" -S "$SOCK" list-sessions -V
check 1 "" "$NOSOCK" -S "$SOCK" list-sessions -- -V
# A lone "-" is a word that is not an option: it is the command.
check 1 "" "$NOSOCK" -S "$SOCK" -N -
check 1 "" "$NOSOCK" -S "$SOCK" -l - -V
# So is a word with a "-" that no option takes, here after a letter.
check 1 "" "$NOSOCK" -S "$SOCK" -l- -V

# The options that stop at once, or that stop with the command.
check 1 "" "$USAGE" -c 'echo x' list-sessions
check 1 "" "$USAGE" -D list-sessions
check 1 "" "$NOSOCK" -S "$SOCK" -N -c true
exit 0
