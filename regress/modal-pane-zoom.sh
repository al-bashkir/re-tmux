#!/bin/sh

# A modal pane (new-pane -O, tmux d98635e1bd) unzooms a zoomed window and zooms
# it again when the modal pane is closed. A window that was not zoomed stays
# unzoomed.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	$TMUX kill-server >/dev/null 2>&1
}
fail()
{
	echo "$*" >&2
	cleanup
	exit 1
}
must_equal()
{
	got=$1
	want=$2
	what=$3
	[ "$got" = "$want" ] || fail "$what: got '$got', expected '$want'"
}
zoomed()
{
	$TMUX display-message -p '#{window_zoomed_flag}'
}

cleanup

$TMUX new-session -d -s main -x 80 -y 24 'sleep 100' || exit 1
$TMUX set -g default-command 'sleep 100'
$TMUX split-window -d || fail "split-window failed"

# Not zoomed: it stays so.
$TMUX new-pane -O || fail "new-pane -O failed"
must_equal "$(zoomed)" "0" "window zoomed by a modal pane"
$TMUX kill-pane -t "$($TMUX display-message -p '#{window_modal_pane}')" ||
	fail "kill-pane failed"
must_equal "$(zoomed)" "0" "window zoomed after the modal pane"

# Zoomed: unzoomed while the modal pane exists, zoomed again after it.
$TMUX resize-pane -Z -t %0 || fail "resize-pane -Z failed"
must_equal "$(zoomed)" "1" "window not zoomed"
$TMUX new-pane -O || fail "new-pane -O in a zoomed window failed"
must_equal "$(zoomed)" "0" "window zoomed with a modal pane"
$TMUX kill-pane -t "$($TMUX display-message -p '#{window_modal_pane}')" ||
	fail "kill-pane failed"
must_equal "$(zoomed)" "1" "window not zoomed again"
must_equal "$($TMUX display-message -p '#{pane_id}')" "%0" "active pane"

# A modal pane that cannot be made leaves the zoom as it was.
$TMUX new-pane -O 'sleep 100' || fail "new-pane -O failed"
$TMUX new-pane -O 2>/dev/null && fail "second modal pane was made"
must_equal "$(zoomed)" "0" "zoom after a refused second modal pane"
$TMUX kill-pane -t "$($TMUX display-message -p '#{window_modal_pane}')" ||
	fail "kill-pane failed"
must_equal "$(zoomed)" "1" "window not zoomed after the refused modal pane"

cleanup
exit 0
