#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 leaves the cursor outside the view after such a search.

# copy-mode with emacs keys: a search down puts the cursor just after the match.
# After a match at the right edge of the last row that is the next line: the view
# goes down with the cursor. After a match in the last cell of the grid there is
# no next line: with wrap-search the cursor is after the last column then.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
trap '$TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null' EXIT

. ./regress-common.inc

fail() { echo "$place, $command: $1" >&2; exit 1; }

$TMUX new-session -d -x 12 -y 6 'sleep 100' || exit 1
$TMUX set -g status off \; set -g window-size manual \; \
    set -gw mode-keys emacs || exit 1
$TMUX2 new-session -d -x 12 -y 6 "$TMUX attach" \; set -g status off || exit 1
wait_for_clients 1 $TMUX || exit 1

# The last two rows that the client shows.
screen_end() { $TMUX2 capture-pane -p -S 4; }

# The cursor and the lines below the view.
at() {
	$TMUX display-message -p '#{copy_cursor_x},#{copy_cursor_y}/#{scroll_position}'
}

# start PLACE: search for a match that ends at the right edge of the last row,
# with PLACE lines below it, or in the last cell of the grid (end; short: with
# no history).
start() {
	place=$1 command=search-forward
	text='a word\n1\n2\n3\n4\n5\n6\n7\n8\n9\ntwo hereword'
	move='start-of-line'
	case $place in
	1) text="$text\\n" move="-N 1 scroll-up ; send -X top-line" ;;
	3) text="$text\\nafter 1\\nafter 2\\n" move="-N 3 scroll-up ; send -X top-line" ;;
	short) text='1\n2\n3\n4\n5\ntwo hereword' ;;
	esac
	$TMUX new-window -k -t :0 "printf '$text'; exec sleep 100" || exit 1
	wait_for_text hereword $TMUX capture-pane -p || fail "no text"
	$TMUX copy-mode || exit 1
	# shellcheck disable=SC2086
	$TMUX send -X $move || exit 1
	$TMUX send -X search-forward word || fail "no answer"
}

# after PLACE COMMAND WANT: the cursor after the search and then the command.
after() {
	start "$1"
	command=$2
	# shellcheck disable=SC2086
	timeout 5 $TMUX send -X $2 || fail "no answer"
	got=$(timeout 5 $TMUX display-message -p \
	    '#{copy_cursor_x},#{copy_cursor_y}/#{scroll_position}') ||
		fail "no answer"
	[ "$got" = "$3" ] || fail "cursor at $got, expected $3"
}

# The line after the match is on the last row, and the cursor goes on from it.
start 1
[ "$(at)" = 0,5/0 ] || fail "cursor at $(at), expected 0,5/0"
start 3
[ "$(at)" = 0,5/2 ] || fail "cursor at $(at), expected 0,5/2"
[ "$($TMUX display-message -p '#{copy_cursor_line}')" = 'after 1' ] ||
	fail "not on the line after the match"
wait_for_output 'two hereword
after 1' screen_end || fail "the client shows: $(screen_end)"

for command in cursor-down cursor-right end-of-line next-word scroll-down \
    select-line; do
	after 1 $command 0,5/0
done
after 1 cursor-up 12,4/0
after 3 cursor-right 1,5/2
after 3 end-of-line 7,5/2
after 3 cursor-down 0,5/1
after 3 '-N 9 cursor-down' 0,5/0

# At the end of the grid: after the last column, and the next search goes on from
# the first cell.
start end
[ "$(at)" = 12,5/0 ] || fail "cursor at $(at), expected 12,5/0"
after end cursor-down 12,5/0
after end cursor-right 12,5/0
after end cursor-up 1,4/0
after end start-of-line 0,5/0
after end back-to-indentation 0,5/0
after end search-reverse 8,5/0
after end search-again 6,0/5
after end 'search-forward d' 6,0/5

# The first cell is on the screen when there is no history: the cursor goes there.
start short
[ "$(at)" = 0,0/0 ] || fail "cursor at $(at), expected 0,0/0"

# Without wrap-search the cursor stays on the last cell.
$TMUX set -gw wrap-search off || exit 1
start end
[ "$(at)" = 11,5/0 ] || fail "no wrap: cursor at $(at), expected 11,5/0"
after end search-again 11,5/0
exit 0
