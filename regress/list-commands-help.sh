#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 has no descriptions and no -h.

# list-commands -h gives the name and the description of each command, -hh the
# usage and the description below it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

check()
{
	v=$($TMUX "$@") || fail "$*: failed"
	[ "$v" = "$want" ] || fail "$*: '$v', expected '$want'"
}

$TMUX new-session -d 'exec sleep 100' || exit 1

# The names are padded to the longest name of the listed commands.
want='list-commands List commands or show command syntax.'
check list-commands -h list-commands
want='lock-client Lock a client.'
check list-commands -h lock-client
v=$($TMUX list-commands -h | grep '^bind-key ')
[ "$v" = 'bind-key             Bind a key to one or more commands.' ] ||
	fail "-h: '$v'"

want='lock-client (lockc) [-t target-client]
    Lock a client.'
# -u: a client that is not UTF-8 gets "_" for the line break.
check -u list-commands -hh lock-client
want='Lock a client.'
check list-commands -F '#{command_list_description}' lock-client

# Each command has a description.
n=$($TMUX list-commands -F '#{command_list_description}' | grep -c '^$')
[ "$n" = 0 ] || fail "$n commands with no description"

# The default alias help.
want='lock-client Lock a client.'
check help lock-client

$TMUX kill-server 2>/dev/null
exit 0
