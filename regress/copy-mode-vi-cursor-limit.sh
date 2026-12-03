#!/bin/sh

# With mode-keys vi the copy mode cursor cannot go into the invisible cell
# after the text of a line; with emacs it can. A rectangle selection can use
# the extra cell also with vi.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# x: the x position of the cursor.
x() { $TMUX display -p '#{copy_cursor_x}'; }

$TMUX new -d -x30 -y8 "printf 'hello\n\nab\n'; cat" || exit 1
$TMUX set -g status off || exit 1
sleep 1

# check KEYS END-OF-LINE-X RIGHT-X
check() {
	$TMUX set -w mode-keys $1 || exit 1
	$TMUX copy-mode || exit 1
	$TMUX send -X top-line || exit 1
	$TMUX send -X start-of-line || exit 1

	$TMUX send -X end-of-line || exit 1
	[ "$(x)" = "$2" ] || fail "$1: end-of-line is $(x), want $2"

	$TMUX send -X start-of-line || exit 1
	for i in 1 2 3 4 5 6 7 8; do
		$TMUX send -X cursor-right || exit 1
	done
	# The cursor wraps to the next lines at the end of each line.
	[ "$(x)" = "$3" ] || fail "$1: after cursor-right x is $(x), want $3"
	$TMUX send -X cancel
}

check vi 4 0
check emacs 5 1

# On an empty line the cursor stays at 0 with vi.
$TMUX set -w mode-keys vi || exit 1
$TMUX copy-mode || exit 1
$TMUX send -X top-line || exit 1
$TMUX send -X cursor-down || exit 1
$TMUX send -X end-of-line || exit 1
[ "$(x)" = 0 ] || fail "empty line: end-of-line is $(x)"
$TMUX send -X cancel

# A rectangle selection can go to the extra cell.
$TMUX copy-mode || exit 1
$TMUX send -X top-line || exit 1
$TMUX send -X begin-selection || exit 1
$TMUX send -X rectangle-toggle || exit 1
$TMUX send -X end-of-line || exit 1
# (tmux 3.8 goes to the end of the screen line, the limit here is the extra
# cell after the text.)
[ "$(x)" -ge 5 ] || fail "rectangle: end-of-line is $(x), want at least 5"
$TMUX send -X cancel

$TMUX kill-server 2>/dev/null
exit 0
