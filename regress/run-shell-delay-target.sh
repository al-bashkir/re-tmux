#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 takes a negative delay.

# run-shell: -d waits before it runs the command (a foreground command keeps
# the client until it has run, and -b does not); 0 does not wait, and a bad or
# negative time is an error. -C runs a tmux command, also with a delay
# and a target. -t puts the output in a pane (in view mode) instead of the
# client, for a command that ends and for one in the background. The exit
# status is the status of the command, with the text "'cmd' returned N" after
# its output.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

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

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# now: the time in milliseconds.
now() { echo $(($(date +%s%N) / 1000000)); }

# mode PANE: whether the pane is in a mode.
mode() { $TMUX display-message -p -t "$1" '#{pane_in_mode}:#{pane_mode}'; }

# inview PANE WANT: wait (at most 5 s) until the pane is in view mode and its
# first lines are WANT (the lines joined with |).
inview()
{
	n=0
	while :; do
		got=$($TMUX capture-pane -p -M -t "$1" | head -n "$3" | paste -s -d '|' -)
		[ "$(mode "$1")" = "1:view-mode" ] && [ "$got" = "$2" ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "pane $1: mode '$(mode "$1")', text '$got', want '$2'"
		sleep 0.1
	done
}

$TMUX new-session -d -s s -x 80 -y 24 cat || fail "new-session failed"
$TMUX split-window -d -t s: cat || fail "split-window failed"
$TMUX set -g status off || fail "set status failed"

# The output goes to the client; the status of the command is the status of
# the client and its text is after the output (the standard error is not).
want "plain" "$($TMUX run-shell 'echo plain')" plain
want "status text" "$($TMUX run-shell 'echo out; echo err >&2; exit 1' 2>&1)" "out
'echo out; echo err >&2; exit 1' returned 1"
$TMUX run-shell 'exit 3' >/dev/null 2>&1
want "status" "$?" 3
$TMUX run-shell 'true' >/dev/null 2>&1
want "status 0" "$?" 0
want "blank lines" "$($TMUX run-shell 'printf "x\n\ny\n"')" "x

y"
want "no newline" "$($TMUX run-shell 'printf "no newline"')" "no newline"

# -d: a foreground command keeps the client for the delay.
t0=$(now)
want "-d 1" "$($TMUX run-shell -d 1 'echo delayed')" delayed
t1=$(now)
[ $((t1 - t0)) -ge 900 ] || fail "-d 1 waited only $((t1 - t0)) ms"
want "-d 0" "$($TMUX run-shell -d 0 'echo zero')" zero
want "-d -1" "$(err run-shell -d -1 'echo x')" "invalid delay time: -1"
want "-d bad" "$(err run-shell -d abc 'echo x')" "invalid delay time: abc"
want "-d bad 2" "$(err run-shell -d 0.2s 'echo x')" "invalid delay time: 0.2s"
want "-d value" "$(err run-shell -d)" "command run-shell: -d expects an argument"

# -b -d: the client does not wait, and the command runs after the delay.
t0=$(now)
$TMUX run-shell -b -d 2 "echo late >'$OUT/late'" || fail "run-shell -b -d failed"
t1=$(now)
[ $((t1 - t0)) -lt 1500 ] || fail "-b -d waited $((t1 - t0)) ms"
n=0
until [ -f "$OUT/late" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the command after -b -d did not run"
	sleep 0.1
done
t2=$(now)
[ $((t2 - t0)) -ge 1800 ] || fail "the command after -b -d ran after only $((t2 - t0)) ms"

# -C: tmux commands (their output goes to the client), also with a delay and
# a target; a bad command is an error.
$TMUX run-shell -C 'set -g @c 1' || fail "run-shell -C failed"
want "-C" "$($TMUX show-options -gv @c)" 1
want "-C output" "$($TMUX run-shell -C 'display-message -p cmdout')" cmdout
$TMUX run-shell -C 'set -g @a 1 ; set -g @b 2' || fail "run-shell -C two failed"
want "-C two" "$($TMUX show-options -gv @a)$($TMUX show-options -gv @b)" 12
want "-C -t" "$($TMUX run-shell -C -t s:0.1 'display-message -p -t = "#{pane_index}"')" 1
want "-C bad" "$(err run-shell -C 'bad-command')" "unknown command: bad-command"
want "-C -d bad" "$(err run-shell -d 0.2 -C 'bad-command')" "unknown command: bad-command"
t0=$(now)
$TMUX run-shell -d 1 -C 'set -g @d 1' || fail "run-shell -d -C failed"
t1=$(now)
want "-C -d" "$($TMUX show-options -gv @d)" 1
[ $((t1 - t0)) -ge 900 ] || fail "-d 1 -C waited only $((t1 - t0)) ms"

# -t: the output is in the pane, in view mode, and not in the client. The
# other pane stays as it is.
want "-t client" "$($TMUX run-shell -t s:0.0 'echo toPane')" ""
inview s:0.0 toPane 1
want "other pane" "$(mode s:0.1)" "0:"
$TMUX send-keys -t s:0.0 -X cancel || fail "cancel failed"
want "cancel" "$(mode s:0.0)" "0:"
want "-t lines" "$($TMUX run-shell -t s:0.1 'printf "a\nb\n"')" ""
inview s:0.1 'a|b' 2
$TMUX send-keys -t s:0.1 -X cancel || fail "cancel failed"
# -b -t, and -t with a delay.
$TMUX run-shell -b -t s:0.0 'echo bgPane' || fail "run-shell -b -t failed"
inview s:0.0 bgPane 1
$TMUX send-keys -t s:0.0 -X cancel || fail "cancel failed"
$TMUX run-shell -t s:0.1 -d 0.3 'echo delPane' || fail "run-shell -t -d failed"
inview s:0.1 delPane 1

# Errors.
want "flag" "$(err run-shell -x)" "command run-shell: unknown flag -x"

exit 0
