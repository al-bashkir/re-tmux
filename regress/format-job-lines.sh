#!/bin/sh

# The output of a #() job is its last line: the lines that the job has written
# when it ends are read one by one (a run of CR and LF ends a line, an empty
# run at the end gives no line), the text after the last end of line counts
# when the job ends, and the text ends at a NUL byte.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s a -x 60 -y 5 cat || fail "new-session failed"
$TMUX set -g status-interval 0 || fail "set status-interval failed"
$TMUX set -g status-left '' || fail "set status-left failed"
$TMUX set -g window-status-format '' || fail "set window-status-format failed"
$TMUX set -g window-status-current-format '' || fail "set window-status-current-format failed"
$TMUX2 new-session -d -s o -x 60 -y 5 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set status failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

# text: the status line (the last row of the outer pane) with no space at the
# start and the end.
text() { $TMUX2 capture-pane -p -t o | sed -n '5p' | sed -e 's/^ *//' -e 's/ *$//'; }

# check NAME WANT COMMAND: the status line shows the output of the command
# (wait at most 5 s). Each WANT differs from the one before it.
check()
{
	$TMUX set -g status-right "#($3)" || fail "$1: set status-right failed"
	n=0
	while [ "$(text)" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the status line is '$(text)', want '$2'"
		sleep 0.1
	done
}

check "lines" "c" "printf 'a\\nb\\nc\\n'"
check "no end of line" "x" "printf x"
check "text after the last end of line" "b" "printf 'a\\nb'"
check "CR and LF runs" "B" "printf 'a\\r\\n\\r\\nB\\n'"
check "empty end" "a" "printf 'a\\n\\n'"
check "NUL" "N" "printf 'N\\0b\\n'"

exit 0
