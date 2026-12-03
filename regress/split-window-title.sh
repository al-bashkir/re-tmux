#!/bin/sh

# new-pane and split-window take -T: the title of the new pane, expanded as a
# format.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 -s main cat || exit 1

for c in new-pane split-window; do
	t=$($TMUX $c -d -P -F '#{pane_title}' -T 'my title' cat) || fail "$c -T failed"
	[ "$t" = "my title" ] || fail "$c: title '$t'"

	# The format is expanded for the target.
	t=$($TMUX $c -d -P -F '#{pane_title}' -T 's=#{session_name}' cat) || fail "$c -T failed"
	[ "$t" = "s=main" ] || fail "$c: expanded title '$t'"

	# The title is on the pane, not only in the print.
	id=$($TMUX $c -d -P -F '#{pane_id}' -T abc cat) || fail "$c -T failed"
	[ "$($TMUX display-message -p -t "$id" '#{pane_title}')" = abc ] ||
		fail "$c: title not set"
done

$TMUX kill-server 2>/dev/null
exit 0
