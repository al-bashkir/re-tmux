#!/bin/sh

# Fails on tmux 3.8 on purpose: a search that finds nothing is still present.

# A search string of copy mode that holds the four bytes \364\220\200\200 (a
# sequence that tmux 3.8 takes as one character, although it is above U+10FFFF)
# finds the same bytes in the pane, with each of the four search commands and
# with the incremental ones, as tmux 3.8 does. A byte that is not a character
# (\200, \351) is left out of the string, so it finds nothing alone.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s a -x 40 -y 5 \
	"printf 'a\364\220\200\200b\nc\200d\ne\351f\n'; cat" ||
	fail "new-session failed"
# The cursor is at the start of a match in vi mode (in emacs mode it is after it).
$TMUX set-window-option -g mode-keys vi || fail "set-window-option failed"

# Wait until the last line is in the pane (at most 5 s).
n=0
while [ "$($TMUX capture-pane -p -t a | sed -n 3p | sed 's/ *$//' | wc -c)" -le 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the text did not arrive"
	sleep 0.1
done

# check NAME WANT COMMAND ARGUMENT: search with COMMAND from the start of copy
# mode. WANT is the cursor (x:y) and whether a search is present.
check()
{
	name=$1
	want=$2
	cmd=$3
	arg=$(printf -- "$4")
	$TMUX copy-mode -t a || fail "$name: copy-mode failed"
	$TMUX send-keys -t a -X top-line || fail "$name: top-line failed"
	$TMUX send-keys -t a -X start-of-line || fail "$name: start-of-line failed"
	$TMUX send-keys -t a -X "$cmd" "$arg" || fail "$name: search failed"
	got=$($TMUX display-message -p -t a \
		'#{copy_cursor_x}:#{copy_cursor_y}:#{search_present}')
	[ "$got" = "$want" ] || fail "$name: the result is $got, want $want"
	$TMUX send-keys -t a -X cancel || fail "$name: cancel failed"
}

for cmd in search-forward-text search-backward-text search-forward search-backward; do
	check "$cmd char" 1:0:1 $cmd '\364\220\200\200'
	check "$cmd char and b" 1:0:1 $cmd '\364\220\200\200b'
	check "$cmd a and char" 0:0:1 $cmd 'a\364\220\200\200'
	check "$cmd all" 0:0:1 $cmd 'a\364\220\200\200b'
	check "$cmd 200" 0:0:0 $cmd '\200'
	check "$cmd 351" 0:0:0 $cmd '\351'
	check "$cmd c 200 d" 0:0:1 $cmd 'c\200d'
done

# A regular expression has the character in the cells of the string too.
for cmd in search-forward search-backward; do
	check "$cmd regex optional" 0:0:1 $cmd 'a\364\220\200\200?b'
	check "$cmd regex dot" 0:0:1 $cmd 'a.b'
done
check "search-forward regex star" 1:0:1 search-forward '\364\220\200\200*'

for pre in = +; do
	check "forward incremental $pre" 1:0:1 search-forward-incremental "$pre"'\364\220\200\200'
done
check "backward incremental =" 1:0:1 search-backward-incremental '=\364\220\200\200'
check "backward incremental -" 0:0:0 search-backward-incremental '-\364\220\200\200'

stop_server $TMUX || fail "the server does not stop"
exit 0
