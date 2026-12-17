#!/bin/sh

# The commands that if-shell -F and run-shell -C make from their argument are
# parsed from the file and the line of the command that holds them: an error
# has that file, and the line of the command in the argument counted from the
# line of the command that holds it. The format of run-shell -C is expanded
# (the one of if-shell -F is not), and the else command is made only when it
# is used.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15
cd $D || exit 1

$TMUX new -d -s s || exit 1

fail() {
	echo "$1"
	exit 1
}

# An error of the first line of the argument has the line of the command.
cat >a.conf <<EOF
# one
# two
if-shell -F 1 "bogus one"
EOF
out=$($TMUX source-file a.conf 2>&1)
[ "$out" = "$D/a.conf:3: unknown command: bogus" ] || fail "if-shell: '$out'"

# The command that holds the argument ends on line 3 (the line of the closing
# quote). An error of the second line of the argument has the next line, and
# the first command does not run.
cat >b.conf <<EOF
# one
run-shell -C "display-message -p first
bogus two"
EOF
out=$($TMUX source-file b.conf 2>&1)
[ "$out" = "$D/b.conf:4: unknown command: bogus" ] || fail "run-shell -C lines: '$out'"

# The else command is the one that is made when the format is false.
cat >c.conf <<EOF
if-shell -F 0 "bogus one" "bogus two"
EOF
out=$($TMUX source-file c.conf 2>&1)
[ "$out" = "$D/c.conf:1: unknown command: bogus" ] || fail "else: '$out'"
cat >c.conf <<EOF
if-shell -F 0 "bogus one"
set -g @c ok
EOF
out=$($TMUX source-file c.conf 2>&1)
[ -z "$out" ] || fail "no else: '$out'"
[ "$($TMUX show -gqv @c)" = ok ] || fail "no else: command after did not run"

# The format of run-shell -C is expanded, the one of if-shell -F is not.
$TMUX run-shell -C 'set -g @d "#{session_name}"' || fail "run-shell -C"
[ "$($TMUX show -gqv @d)" = s ] || fail "run-shell -C format: '$($TMUX show -gqv @d)'"
$TMUX if-shell -F 1 'set -g @e "#{session_name}"' || fail "if-shell -F"
[ "$($TMUX show -gqv @e)" = '#{session_name}' ] ||
	fail "if-shell -F format: '$($TMUX show -gqv @e)'"

# A command in braces is made when the file is read, and it is run as it is.
cat >d.conf <<EOF
if-shell -F 1 { set -g @f "a b" } { set -g @f no }
EOF
$TMUX source-file d.conf || fail "if-shell braces"
[ "$($TMUX show -gqv @f)" = "a b" ] || fail "braces: '$($TMUX show -gqv @f)'"

# The error of a command string has no file when there is none.
out=$($TMUX run-shell -C "bogus three" 2>&1)
[ "$out" = "unknown command: bogus" ] || fail "no file: '$out'"

exit 0
