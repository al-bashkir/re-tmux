#!/bin/sh

# list-commands with an argument shows one command, found like a command name
# (the name, its alias or a unique prefix) and fails for an unknown or
# ambiguous one. The usage of split-window and display-popup has a space
# before the shell-command and the -T option.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d || exit 1

got=$($TMUX list-commands splitw) || exit 1
case $got in
split-window\ \(splitw\)\ *\ \[-t\ target-pane\]\ \[shell-command*) ;;
*) echo "splitw: $got"; exit 1 ;;
esac

# A unique prefix of the name finds the command, an alias hides the others.
[ "$($TMUX list-commands -F '#{command_list_name}' split-w)" = "split-window" ] ||
	{ echo "prefix"; exit 1; }
[ "$($TMUX list-commands -F '#{command_list_name}' neww)" = "new-window" ] ||
	{ echo "alias"; exit 1; }

# The usage of display-popup and display-menu.
for c in display-popup display-menu; do
	$TMUX list-commands -F '#{command_list_usage}' $c |
		grep -q ' \[-t target-pane\] \[-T title\] ' || { echo "$c usage"; exit 1; }
done

# An unknown command is an error.
got=$($TMUX list-commands nosuchcommand 2>&1) && { echo "unknown: no error"; exit 1; }
[ "$got" = "unknown command: nosuchcommand" ] || { echo "unknown: $got"; exit 1; }

# An ambiguous one too.
got=$($TMUX list-commands display- 2>&1) && { echo "ambiguous: no error"; exit 1; }
case $got in
"ambiguous command: display-, could be: display-menu, display-message, "*) ;;
*) echo "ambiguous: $got"; exit 1 ;;
esac

$TMUX kill-server 2>/dev/null
exit 0
