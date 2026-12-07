#!/bin/sh

# list-commands expands a format for each command, with the keys
# command_list_name, command_list_alias and command_list_usage. The default
# format shows the alias in brackets after the name (none for a command with
# no alias), and a format that expands to nothing shows no line.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d 'sleep 100' || exit 1

# An empty format: no line, and no error.
got=$($TMUX list-commands -F '') || fail "empty format: failed"
[ -z "$got" ] || fail "empty format: '$got'"

# The three keys; a command with no alias has an empty alias.
got=$($TMUX list-commands -F '#{command_list_name}/#{command_list_alias}/#{command_list_usage}' copy-mode) ||
	fail "keys: failed"
[ "$got" = "copy-mode//[-dekHMqSu] [-s src-pane] [-t target-pane]" ] || fail "keys: '$got'"
got=$($TMUX list-commands -F 'x#{command_list_alias}y' lock-server) || fail "alias: failed"
[ "$got" = "xlocky" ] || fail "alias: '$got'"

# The default format.
got=$($TMUX list-commands copy-mode) || fail "default, no alias: failed"
[ "$got" = "copy-mode [-dekHMqSu] [-s src-pane] [-t target-pane]" ] || fail "default, no alias: '$got'"
got=$($TMUX list-commands attach) || fail "default, alias: failed"
[ "$got" = "attach-session (attach) [-dErx] [-c working-directory] [-f flags] [-t target-session]" ] ||
	fail "default, alias: '$got'"

# The order of the commands: by name.
got=$($TMUX list-commands -F '#{command_list_name}' | head -3 | tr '\n' ' ')
[ "$got" = "attach-session bind-key break-pane " ] || fail "order: '$got'"

$TMUX kill-server 2>/dev/null
exit 0
