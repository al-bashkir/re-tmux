#!/bin/sh

# if-shell runs its first command when the shell command ends with status 0 and
# its second command (if there is one) in any other case: a status that is not
# 0, or a signal. A foreground if-shell waits for the commands (the client sees
# their output and their errors), and -b does not wait. The shell command is
# expanded for the target of -t. -F does not run a shell.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# waitopt NAME WANT: wait (at most 5 s) until the user option is WANT.
waitopt()
{
	n=0
	while :; do
		got=$($TMUX show-options -gqv "$1")
		[ "$got" = "$2" ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "option $1: got '$got', want '$2'"
		sleep 0.1
	done
}

$TMUX new-session -d -s s -x 80 -y 24 cat || fail "new-session failed"
$TMUX split-window -d -t s: cat || fail "split-window failed"

# The status of the shell command, in the foreground.
want "true" "$($TMUX if-shell true 'display-message -p yes' 'display-message -p no')" yes
want "false" "$($TMUX if-shell false 'display-message -p yes' 'display-message -p no')" no
want "status 3" "$($TMUX if-shell 'exit 3' 'display-message -p yes' 'display-message -p no')" no
want "signal" "$($TMUX if-shell 'kill -9 $$' 'display-message -p yes' 'display-message -p no')" no
want "no else" "$($TMUX if-shell false 'display-message -p yes')" ""
want "no else true" "$($TMUX if-shell true 'display-message -p yes')" yes

# A foreground if-shell waits for its commands, and gives their errors.
out=$($TMUX if-shell true 'bad-command' 2>&1) && fail "bad command: no error"
want "bad command" "$out" "unknown command: bad-command"
out=$($TMUX if-shell false 'display-message -p yes' 'bad-else' 2>&1) && fail "bad else: no error"
want "bad else" "$out" "unknown command: bad-else"

# -b does not wait; the commands run when the shell command has ended.
$TMUX if-shell -b true 'set -g @b yes' 'set -g @b no' || fail "if-shell -b failed"
waitopt @b yes
$TMUX if-shell -b 'exit 1' 'set -g @c yes' 'set -g @c no' || fail "if-shell -b false failed"
waitopt @c no
$TMUX if-shell -b false 'set -g @d yes' || fail "if-shell -b no else failed"
$TMUX if-shell -b true 'set -g @d yes' || fail "if-shell -b second failed"
waitopt @d yes

# The shell command is expanded for the target pane.
want "-t" "$($TMUX if-shell -t s:0.1 '[ "#{pane_index}" = 1 ]' 'display-message -p one' 'display-message -p other')" one
want "-t 0" "$($TMUX if-shell -t s:0.0 '[ "#{pane_index}" = 1 ]' 'display-message -p one' 'display-message -p other')" other

# -F does not run a shell: the text is the condition.
want "-F 1" "$($TMUX if-shell -F 1 'display-message -p yes' 'display-message -p no')" yes
want "-F 0" "$($TMUX if-shell -F 0 'display-message -p yes' 'display-message -p no')" no
want "-F empty" "$($TMUX if-shell -F '' 'display-message -p yes' 'display-message -p no')" no
want "-F format" "$($TMUX if-shell -F -t s:0.1 '#{pane_index}' 'display-message -p yes' 'display-message -p no')" yes
want "-F no else" "$($TMUX if-shell -F 0 'display-message -p yes')" ""

exit 0
