#!/bin/sh

# A line of a read-only control client does not set variables of the global
# environment: the parser sets NAME=value before the commands are checked.
# Fails on tmux 3.8 on purpose: C 3.8 sets the variables of every control line.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
trap "rm -f $TMP" 0 1 15

$TMUX -f/dev/null new -d -s s || exit 1
printf 'RO_ONE=x\nRO_TWO=x list-clients -F two\n%%hidden RO_THREE=x\nlist-clients -F end\n' |
	$TMUX -C attach -r -t s >$TMP 2>&1
grep -q '^end$' $TMP || { echo "no output at the end:"; cat $TMP; exit 1; }
env=$($TMUX show-environment -g; $TMUX show-environment -gh)

# A client that is not read-only still sets them.
printf 'RW_ONE=x\nlist-clients -F end\n' | $TMUX -C attach -t s >$TMP 2>&1
grep -q '^end$' $TMP || { echo "no output at the end:"; cat $TMP; exit 1; }
rw=$($TMUX show-environment -g RW_ONE)
$TMUX kill-server 2>/dev/null

echo "$env" | grep '^RO_' && { echo "a read-only client set a variable"; exit 1; }
[ "$rw" = RW_ONE=x ] || { echo "RW_ONE is [$rw]"; exit 1; }
exit 0
