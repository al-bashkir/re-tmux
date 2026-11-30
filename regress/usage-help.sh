#!/bin/sh

# -h shows the usage on the standard output and exits 0. A wrong option shows
# the usage on the standard error and exits 1. The usage has no empty line.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMP=$(mktemp -d)
trap "rm -rf $TMP" 0 1 15
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; exit 1; }
# The usage text without the program name and the indent of the second line.
flat() { sed -e 's/^usage: [^ ]* /usage: /' -e 's/^ *\[/[/' "$1"; }

$TMUX -h >$TMP/out 2>$TMP/err
[ "$?" = 0 ] || fail "-h: exit status $?"
[ -s $TMP/err ] && fail "-h: output on stderr: $(cat $TMP/err)"
[ "$(flat $TMP/out | wc -l)" = 2 ] || fail "-h: lines: $(cat $TMP/out)"
flat $TMP/out | head -1 | grep -q '^usage: \[-2CDhlNuVv\] ' || fail "-h: $(cat $TMP/out)"

$TMUX -Z >$TMP/out 2>$TMP/err
[ "$?" = 1 ] || fail "-Z: exit status $?"
[ -s $TMP/out ] && fail "-Z: output on stdout: $(cat $TMP/out)"
grep -q 'unknown option -- Z' $TMP/err || fail "-Z: $(cat $TMP/err)"
[ "$(grep -c '^usage: ' $TMP/err)" = 1 ] || fail "-Z: $(cat $TMP/err)"
[ "$(grep -c '^$' $TMP/err)" = 0 ] || fail "-Z: empty line: $(cat $TMP/err)"

# A long option is an unknown option "-".
$TMUX --version >$TMP/out 2>$TMP/err
[ "$?" = 1 ] || fail "--version: exit status $?"
grep -q 'unknown option -- -$' $TMP/err || fail "--version: $(cat $TMP/err)"
[ "$(grep -c '^usage: ' $TMP/err)" = 1 ] || fail "--version: $(cat $TMP/err)"

exit 0
