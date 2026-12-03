#!/bin/sh

# Expanding a command alias does not leave the temporary commands behind: the
# server does not grow with the number of commands run through an alias. A
# control client sends every command on its own line, so each is parsed and
# freed on its own.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 || exit 1
$TMUX set -s 'command-alias[100]' 'foo=set -g @x 1' || exit 1
$TMUX set -s 'command-alias[101]' 'bar=' || exit 1

pid=$($TMUX display-message -p '#{pid}')
rss()
{
	sed -n 's/^VmRSS:[[:space:]]*\([0-9]*\) kB$/\1/p' /proc/$pid/status
}
[ -r /proc/$pid/status ] && [ -n "$(rss)" ] || { $TMUX kill-server; exit 0; }

# One round first, so the memory that is kept for a first use is counted.
yes foo | head -n 1000 | $TMUX -C attach >/dev/null 2>&1
before=$(rss)

# 100000 commands: a leak of the alias commands is more than 30 MB.
yes foo | head -n 100000 | $TMUX -C attach >/dev/null 2>&1
yes bar | head -n 100000 | $TMUX -C attach >/dev/null 2>&1
after=$(rss)

[ "$($TMUX display-message -p '#{@x}')" = 1 ] || fail "the alias did not run"
[ $((after - before)) -lt 20000 ] ||
	fail "the server grew by $((after - before)) kB"

$TMUX kill-server 2>/dev/null
exit 0
