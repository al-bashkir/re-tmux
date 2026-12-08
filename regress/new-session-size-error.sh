#!/bin/sh

# new-session -x and -y: the error names the cause that strtonum gives:
# "width invalid", "width too small", "width too large" (and the same for
# "height"). A size from 1 to 65535, and "-", is good.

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

trap '$TMUX kill-server 2>/dev/null; rm -rf "$OUT"' EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

want "-x bad" "$(err new-session -d -x bad)" "width invalid"
want "-x empty" "$(err new-session -d -x '')" "width invalid"
want "-x 0" "$(err new-session -d -x 0)" "width too small"
want "-x -1" "$(err new-session -d -x -1)" "width too small"
want "-x 65536" "$(err new-session -d -x 65536)" "width too large"
want "-y bad" "$(err new-session -d -y bad)" "height invalid"
want "-y 0" "$(err new-session -d -y 0)" "height too small"
want "-y 65536" "$(err new-session -d -y 65536)" "height too large"
want "-x bad -y bad" "$(err new-session -d -x bad -y bad)" "width invalid"

# A good size makes the session.
$TMUX new-session -d -s s1 -x 200 -y 10 sleep 100 || fail "new-session -x 200 -y 10 failed"
want "size" "$($TMUX display-message -p -t s1 '#{window_width}x#{window_height}')" "200x10"
$TMUX new-session -d -s s2 -x 65535 -y 65535 sleep 100 || fail "new-session -x 65535 -y 65535 failed"

exit 0
