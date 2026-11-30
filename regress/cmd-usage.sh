#!/bin/sh

# The usage of a command (list-commands) has the names of the manual page.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

# chk command part-of-usage
chk() {
	line=$($TMUX list-commands "$1")
	case "$line" in
	*"$2"*) ;;
	*) echo "$1: $line"; exit 1 ;;
	esac
}

# These commands act on a client, not on a pane.
chk command-prompt '[-t target-client]'
chk confirm-before '[-t target-client]'

exit 0
