#!/bin/sh

# Fails on tmux 3.8 on purpose: a search that finds nothing is present, count 0.

# copy-mode search commands that no other script runs: search-again and
# search-reverse (also after a backward search), search-forward-text and
# search-backward-text (the text is not a regular expression),
# search-backward-incremental and search-forward-incremental with the prefixes
# =, + and -, and next-prompt and previous-prompt with the marks of the shell
# (OSC 133 A and C).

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

# mk NAME SHELL-COMMAND: a session of 40x10 whose pane shows the output of the
# command and then "ready"; wait (at most 10 s) for it. The key tables are vi.
mk()
{
	$TMUX new-session -d -s "$1" -x 40 -y 10 "$2; printf ready; cat" ||
		fail "new-session $1 failed"
	n=0
	while ! $TMUX capture-pane -p -t "$1" | grep -q 'ready'; do
		n=$((n + 1))
		[ $n -lt 100 ] || fail "no output of $1"
		sleep 0.1
	done
	$TMUX set -wt "$1" mode-keys vi || fail "set mode-keys failed"
}

# X SESSION COMMAND...: send-keys -X to the pane; it must print nothing.
X()
{
	t=$1
	shift
	out=$($TMUX send-keys -t "$t" -X "$@" 2>&1) || fail "send-keys -X $*: failed: $out"
	[ -z "$out" ] || fail "send-keys -X $*: printed '$out'"
}

# start SESSION: a new copy mode at the first column of the first row.
start()
{
	$TMUX copy-mode -q -t "$1" || fail "copy-mode -q failed"
	$TMUX copy-mode -t "$1" || fail "copy-mode failed"
	X "$1" history-top
	X "$1" start-of-line
}

# pos SESSION: the cursor, and the text and the number of the matches (none:
# the search is not shown).
pos() { $TMUX display-message -p -t "$1" '#{copy_cursor_x},#{copy_cursor_y} #{search_present}:#{search_count}:#{search_match}'; }

mk s "printf 'one two three\nTwo again\nthree.x two\nfour a.b a-b\nfive two\n\nsix\nseven two\n'"

# search-again goes on in the direction of the last search and search-reverse
# the other way; both wrap at the ends of the text.
start s
X s search-forward two
want "search-forward" "$(pos s)" "4,0 1:5:two"
X s search-again
want "search-again" "$(pos s)" "0,1 1:5:Two"
X s search-again
want "search-again 2" "$(pos s)" "8,2 1:5:two"
X s search-reverse
want "search-reverse" "$(pos s)" "0,1 1:5:Two"
X s search-reverse
want "search-reverse 2" "$(pos s)" "4,0 1:5:two"
X s search-reverse
want "search-reverse wraps" "$(pos s)" "6,7 1:5:two"
X s search-reverse
want "search-reverse 4" "$(pos s)" "5,4 1:5:two"
X s search-again
want "search-again wraps back" "$(pos s)" "6,7 1:5:two"

# The text forms: the dot is a dot, a bracket is a bracket. The regular
# expression forms find more.
start s
X s search-forward-text 'a.b'
want "search-forward-text" "$(pos s)" "5,3 1:1:a.b"
start s
X s search-forward 'a.b'
want "search-forward with a dot" "$(pos s)" "5,3 1:2:a.b"
start s
X s search-forward-text 'T[w]o'
want "search-forward-text with a bracket" "$(pos s)" "0,0 1:0:"
start s
X s search-forward 'T[w]o'
want "search-forward with a bracket" "$(pos s)" "0,1 1:1:Two"
start s
X s search-forward-text nomatch
want "search-forward-text with no match" "$(pos s)" "0,0 1:0:"
start s
X s history-bottom
X s search-backward-text two
want "search-backward-text" "$(pos s)" "6,7 1:5:two"
X s search-again
want "search-again after a backward search" "$(pos s)" "5,4 1:5:two"
X s search-reverse
want "search-reverse after a backward search" "$(pos s)" "6,7 1:5:two"
X s search-backward-text 'a.b'
want "search-backward-text with a dot" "$(pos s)" "5,3 1:1:a.b"
X s search-backward 'a.b'
want "search-backward with a dot" "$(pos s)" "9,3 1:2:a-b"

# The incremental search takes a prefix: = starts a search from the place where
# the mode was when the search began; + goes to the next match; - to the
# previous one. An empty text (only the prefix) clears the search and puts the
# cursor back.
start s
X s history-bottom
X s search-backward-incremental '=two'
want "search-backward-incremental =" "$(pos s)" "6,7 1:5:two"
X s search-backward-incremental '-two'
want "search-backward-incremental -" "$(pos s)" "6,7 1:5:two"
X s search-backward-incremental '+two'
want "search-backward-incremental +" "$(pos s)" "4,0 1:5:two"
X s search-backward-incremental '+two'
want "search-backward-incremental + 2" "$(pos s)" "0,1 1:5:Two"
X s search-backward-incremental '+two'
want "search-backward-incremental + 3" "$(pos s)" "8,2 1:5:two"
X s search-backward-incremental '='
want "search-backward-incremental with no text" "$(pos s)" "0,9 0::"
X s search-backward-incremental '=nomatch'
want "search-backward-incremental with no match" "$(pos s)" "0,9 1:0:"
X s search-backward-incremental '=thr'
want "search-backward-incremental thr" "$(pos s)" "0,2 1:2:thr"
X s search-again
want "search-again after it" "$(pos s)" "8,0 1:2:thr"
start s
X s search-forward-incremental '=two'
want "search-forward-incremental =" "$(pos s)" "4,0 1:5:two"
X s search-forward-incremental '+two'
want "search-forward-incremental +" "$(pos s)" "0,1 1:5:Two"
X s search-forward-incremental '-two'
want "search-forward-incremental -" "$(pos s)" "0,1 1:5:Two"
X s search-forward-incremental '-two'
want "search-forward-incremental - 2" "$(pos s)" "0,1 1:5:Two"
X s search-forward-incremental ''
want "search-forward-incremental with no text" "$(pos s)" "12,0 1:5:"

# The marks of the shell: a prompt is the line with the mark A, and with -o the
# first line of the output (the mark C). The commands stop at the last and the
# first one.
mk q "printf '\\033]133;A\\033\\\\> cmd1\\n\\033]133;C\\033\\\\out1a\\nout1b\\n\\033]133;A\\033\\\\> cmd2\\n\\033]133;C\\033\\\\out2\\n\\033]133;A\\033\\\\> cmd3\\nlast\\n'"
want "the screen of the marks" "$($TMUX capture-pane -p -t q | head -n 8 | tr '\n' '|')" '> cmd1|out1a|out1b|> cmd2|out2|> cmd3|last|ready|'
start q
want "prompt start" "$(pos q | cut -d' ' -f1)" "0,0"
for step in 0,3 0,5 0,5 0,5; do
	X q next-prompt
	want "next-prompt" "$(pos q | cut -d' ' -f1)" "$step"
done
for step in 0,3 0,0 0,0 0,0; do
	X q previous-prompt
	want "previous-prompt" "$(pos q | cut -d' ' -f1)" "$step"
done
start q
for step in 0,1 0,4 0,4; do
	X q next-prompt -o
	want "next-prompt -o" "$(pos q | cut -d' ' -f1)" "$step"
done
for step in 0,1 0,1 0,1; do
	X q previous-prompt -o
	want "previous-prompt -o" "$(pos q | cut -d' ' -f1)" "$step"
done

exit 0
