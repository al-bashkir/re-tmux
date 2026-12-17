#!/bin/sh

# The words of a command line go to the server as they are, also when they are not valid UTF-8
# (here 0xe9 and 0x80): in the words of a command, in the text of a command that is parsed, and in
# the words of two commands that the line joins with ';'. This is as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	stop_server $TMUX
	rm -rf "$OUT"
}
trap cleanup EXIT

# bytes TEXT: the text and a new line, as the output of od -c.
bytes() { printf '%s\n' "$1" | od -An -c | tr -s ' ' | tr -d '\n'; }

# want NAME GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

e=$(printf 'a\351b')
h=$(printf 'a\200b')

# A word of a command: the option keeps its bytes.
for b in "$e" "$h"; do
	$TMUX set-option -g @v "$b" || fail "set-option failed"
	want "set-option $(bytes "$b")" "$($TMUX show-options -gqv @v | od -An -c | tr -s ' ' | tr -d '\n')" "$(bytes "$b")"
done

# The text of a command that has the bytes in a word: the same result.
$TMUX set-option -g @v none
$TMUX if-shell -F 1 "set-option -g @v $e" || fail "if-shell failed"
want "if-shell" "$($TMUX show-options -gqv @v | od -An -c | tr -s ' ' | tr -d '\n')" "$(bytes "$e")"

# Several words, with a word that has a space and a quote: each one stays a word.
$TMUX set-option -g @v none
$TMUX set-option -g @v "x y" ';' set-option -ga @v "'$e'" || fail "two commands failed"
want "two commands" "$($TMUX show-options -gqv @v | od -An -c | tr -s ' ' | tr -d '\n')" "$(bytes "x y'${e}'")"

# A format with the bytes in it: the display of the message has them.
want "display-message" "$($TMUX display-message -p "$e" | od -An -c | tr -s ' ' | tr -d '\n')" "$(bytes "$e")"
exit 0
