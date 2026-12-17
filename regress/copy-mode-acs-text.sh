#!/bin/sh

# Copy mode copies a cell that was drawn with the line drawing character set
# (ESC ( 0) as the UTF-8 character that the terminal would draw, whatever the
# client is. A cell of that set that has no such character is copied as it is.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null
}
trap cleanup 0 1 15

cleanup

# l q x k are the corners and lines of a box, A is no line character.
$TMUX new-session -d -s s -x 40 -y 5 \
	"printf '\\033(0lqxkA\\033(B\\n'; printf ready; exec cat" || exit 1
$TMUX set-option -g status off || exit 1
$TMUX set-option -g mode-keys emacs || exit 1
n=0
while ! $TMUX capture-pane -p -t s | grep -q ready; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no output"
	sleep 0.1
done

$TMUX copy-mode -t s || fail "copy-mode failed"
$TMUX send-keys -t s -X history-top || fail "history-top failed"
$TMUX send-keys -t s -X select-line || fail "select-line failed"
$TMUX send-keys -t s -X copy-selection-and-cancel || fail "copy-selection-and-cancel failed"

want=$(printf '\342\224\214\342\224\200\342\224\202\342\224\220A.')
got=$($TMUX show-buffer; printf .)
[ "$got" = "$want" ] || fail "buffer: $(printf %s "$got" | od -An -c | tr -d ' ')"

exit 0
