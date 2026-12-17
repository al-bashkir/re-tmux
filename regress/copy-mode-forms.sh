#!/bin/sh

# copy-mode and clock-mode: the modes stack (the last one is shown), -q leaves
# all of them, -u and -d move by a page (-d with -e leaves the mode at the
# bottom), -M does nothing when there is no mouse event, -S with no mouse
# does not change the mode, -s takes the text of another pane, and a mode
# that is already the first one stays as it is.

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

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# ok ARGS...: a command that must work and print nothing.
ok()
{
	out=$($TMUX "$@" 2>&1) || fail "$*: failed: $out"
	[ -z "$out" ] || fail "$*: printed '$out'"
}

# show FORMAT: the format of the pane.
show() { $TMUX display-message -p -t s "$1"; }

# The pane has 60 lines and stays.
$TMUX new-session -d -s s -x 40 -y 10 \
	"i=1; while [ \$i -le 60 ]; do echo line\$i; i=\$((i + 1)); done; echo ready; cat" ||
	fail "new-session failed"
n=0
while ! $TMUX capture-pane -p -t s | grep -q '^ready$'; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no output"
	sleep 0.1
done
want "no mode" "$(show '#{pane_in_mode}:#{pane_mode}')" "0:"

# One mode, and a second one on top of it.
ok copy-mode -t s
want "copy-mode" "$(show '#{pane_in_mode}:#{pane_mode}')" "1:copy-mode"
ok copy-mode -t s
want "copy-mode again" "$(show '#{pane_in_mode}:#{pane_mode}')" "1:copy-mode"
ok clock-mode -t s
want "clock-mode" "$(show '#{pane_in_mode}:#{pane_mode}')" "2:clock-mode"
ok clock-mode -t s
want "clock-mode again" "$(show '#{pane_in_mode}:#{pane_mode}')" "2:clock-mode"
ok copy-mode -t s
want "copy-mode on top" "$(show '#{pane_in_mode}:#{pane_mode}')" "2:copy-mode"

# -q leaves all the modes, also when there is none.
ok copy-mode -q -t s
want "-q" "$(show '#{pane_in_mode}:#{pane_mode}')" "0:"
ok copy-mode -q -t s
want "-q with no mode" "$(show '#{pane_in_mode}:#{pane_mode}')" "0:"

# -u: a page up. -d: a page down. -d with -e leaves the mode at the bottom.
ok copy-mode -u -t s
want "-u" "$(show '#{pane_in_mode}:#{scroll_position}')" "1:8"
ok copy-mode -u -t s
want "-u again" "$(show '#{pane_in_mode}:#{scroll_position}')" "1:16"
ok copy-mode -d -t s
want "-d" "$(show '#{pane_in_mode}:#{scroll_position}')" "1:8"
ok copy-mode -d -e -t s
want "-d -e" "$(show '#{pane_in_mode}')" "0"
ok copy-mode -d -e -t s
want "-d -e at the bottom" "$(show '#{pane_in_mode}')" "0"

# -M: no mouse event, so nothing. -S: the mode is made and scrolled as the slider says (here
# to the top, as the command has no mouse).
ok copy-mode -M -t s
want "-M" "$(show '#{pane_in_mode}')" "0"
ok copy-mode -S -t s
want "-S" "$(show '#{pane_in_mode}:#{scroll_position}')" "1:52"
ok copy-mode -q -t s

# -s: the text of the other pane is shown.
$TMUX split-window -d -t s "echo other-text; cat" || fail "split-window"
n=0
while ! $TMUX capture-pane -p -t s.1 | grep -q '^other-text$'; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no output of the other pane"
	sleep 0.1
done
ok copy-mode -s s.1 -t s.0
want "-s" "$($TMUX display-message -p -t s.0 '#{pane_in_mode}')" "1"
ok send-keys -t s.0 -X history-top
ok send-keys -t s.0 -X start-of-line
ok send-keys -t s.0 -X search-forward other-text
want "-s search" "$($TMUX display-message -p -t s.0 '#{copy_cursor_y}')" "0"
ok copy-mode -q -t s.0

exit 0
