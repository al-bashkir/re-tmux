#!/bin/sh

# A Korean Hangul Jamo leading consonant (choseong, U+1100 to U+115F) always
# starts a new cell, even after a zero width joiner, and a vowel or a trailing
# consonant still combines with the character before it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# probe text wanted-cursor-x wanted-line
probe() {
	LC_ALL=C.UTF-8 $TMUX new -d -x20 -y5 "printf '$1'; cat" || exit 1
	sleep 0.5
	cx=$($TMUX display -p '#{cursor_x}')
	line=$($TMUX capturep -p | head -1)
	$TMUX kill-server 2>/dev/null
	sleep 0.2
	[ "$cx" = "$2" ] || fail "$1: cursor $cx, wanted $2"
	[ "$line" = "$3" ] || fail "$1: line '$line', wanted '$3'"
}

# a, ZWJ, U+1112, X: the choseong is wide and not joined to the ZWJ.
probe 'a\342\200\215\341\204\222X' 4 "a$(printf '\342\200\215\341\204\222')X"
# U+1112 U+1161, U+1112, X: a syllable, then a new choseong.
probe '\341\204\222\341\205\241\341\204\222X' 5 \
    "$(printf '\341\204\222\341\205\241\341\204\222')X"
# U+1112 U+1161 U+11AB, X: one syllable of two cells.
probe '\341\204\222\341\205\241\341\206\253X' 3 \
    "$(printf '\341\204\222\341\205\241\341\206\253')X"

exit 0
