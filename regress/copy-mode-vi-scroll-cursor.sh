#!/bin/sh

# With mode-keys vi, scroll-up and scroll-down keep the cursor on the same text
# when the view scrolls: the cursor row changes with the text (tmux b1054ac227,
# GitHub issue 5216). With mode-keys emacs the cursor stays on its row.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# state: the row of the cursor, the scroll position and the number of the line under it.
state() { $TMUX display -p '#{copy_cursor_y} #{scroll_position} #{copy_cursor_line}'; }

$TMUX new -d -x40 -y10 "seq 1 50; sleep 100" || exit 1
$TMUX set -g status off || exit 1
sleep 1

# check KEYS "STATE after each command"
check() {
	$TMUX set -w mode-keys $1 || exit 1
	$TMUX copy-mode || exit 1
	$TMUX send -X bottom-line || exit 1
	$TMUX send -X cursor-up || exit 1
	$TMUX send -X cursor-up || exit 1
	$TMUX send -X cursor-up || exit 1
	[ "$(state | cut -d' ' -f1,2)" = "6 0" ] || fail "$1: start: $(state)"
	shift
	for want in "$@"; do
		cmd=${want%%:*}
		want=${want#*:}
		$TMUX send -X $cmd || fail "send -X $cmd"
		[ "$(state)" = "$want" ] || fail "$cmd: '$(state)', want '$want'"
	done
	$TMUX send -X cancel
}

check vi "scroll-up:7 1 48" "scroll-up:8 2 48" "scroll-down:7 1 48" "scroll-down:6 0 48"
check emacs "scroll-up:6 1 47" "scroll-up:6 2 46" "scroll-down:6 1 47" "scroll-down:6 0 48"

$TMUX kill-server 2>/dev/null
exit 0
