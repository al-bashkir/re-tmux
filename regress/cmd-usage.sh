#!/bin/sh

# Fails on tmux 3.8 on purpose: the split-window usage has the later flag list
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

# The names of the arguments are the same in all the commands.
chk command-prompt '[-T prompt-type] [template]'
chk confirm-before '[-c confirm-key]'
chk set-environment '[-t target-session] variable [value]'
chk show-environment '[-t target-session] [variable]'
chk show-prompt-history '[-T prompt-type]'
chk clear-prompt-history '[-T prompt-type]'

# Optional arguments have square brackets, and a shell command can have arguments.
chk bind-key 'key [command [argument ...]]'
chk display-menu 'name [key] [command] ...'
chk send-keys '[-t target-pane] [key ...]'
chk set-buffer '[-t target-client] [data]'
chk show-hooks '[-t target-pane] [hook]'
chk run-shell '[-bCE] [-c start-directory] [-d delay]'
chk split-window '[-bdEfhIkPvWZ]'
for c in display-popup new-session new-window respawn-pane respawn-window run-shell split-window; do
	chk $c '[shell-command [argument ...]]'
done

exit 0
