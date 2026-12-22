#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 does not take the word at the cursor when the mode changes.

# The copy mode command selection-mode sets how the selection grows: by
# character (the default), word or line, in full or by the first letter, in any
# case. An unknown value changes nothing.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 "printf 'alpha beta gamma\nsecond line here\n'; sleep 100" || exit 1
sleep 1

# sel "mode command..." : select one cursor-right step from the start of the
# first line, after the mode command, and print what the selection copies.
sel() {
	$TMUX copy-mode || exit 1
	$TMUX send -X history-top || exit 1
	$TMUX send -X start-of-line || exit 1
	$TMUX send -X begin-selection || exit 1
	[ -z "$1" ] || $TMUX send -X $1 || exit 1
	$TMUX send -X cursor-right || exit 1
	$TMUX send -X copy-selection-and-cancel || exit 1
	$TMUX show-buffer
	$TMUX delete-buffer
}

# By word, the selection starts with the word at the cursor, so one step past it takes the next.
for m in word w WORD; do
	[ "$(sel "selection-mode $m")" = "alpha beta" ] || fail "$m: '$(sel "selection-mode $m")'"
done
for m in line l LINE; do
	case "$(sel "selection-mode $m")" in
	"alpha beta gamma"*) ;;
	*) fail "$m: '$(sel "selection-mode $m")'" ;;
	esac
done
for m in "selection-mode char" "selection-mode c" "selection-mode" "selection-mode foo" ""; do
	[ "$(sel "$m")" = a ] || fail "'$m': '$(sel "$m")'"
done

$TMUX kill-server 2>/dev/null
exit 0
