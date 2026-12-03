#!/bin/sh

# A read-only control client may run only read-only commands, as a read-only
# client on the command line: other commands give "client is read-only".
# Fails on tmux 3.8 on purpose: C 3.8 runs every command of a read-only control
# client (tmux fixed it after 3.8 in 610bf013).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
MARK=$(mktemp -u)
trap "rm -f $TMP $MARK" 0 1 15

$TMUX -f/dev/null new -d -s s || exit 1
printf 'rename-session -t s renamed\nrun-shell "touch %s"\nlist-clients -F ok\n' "$MARK" |
	$TMUX -C attach -r -t s >$TMP 2>&1
sleep 1
name=$($TMUX ls -F '#{session_name}')
$TMUX kill-server 2>/dev/null

[ "$name" = s ] || { echo "session renamed to [$name]"; exit 1; }
[ -e "$MARK" ] && { echo "run-shell ran"; exit 1; }
[ "$(grep -c '^client is read-only$' $TMP)" = 2 ] || { echo "output:"; cat $TMP; exit 1; }
grep -q '^ok$' $TMP || { echo "list-clients gave no output:"; cat $TMP; exit 1; }
exit 0
