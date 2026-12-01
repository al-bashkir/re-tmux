#!/bin/sh

# A movement key (Up, Down, Left, Right, PageUp, PageDown) in an incremental
# prompt (copy mode search) closes the prompt, as in emacs where moving the
# cursor leaves the incremental search. The key is used up by the prompt and
# the cursor stays where the incremental search found the text. Other keys do
# not close the prompt.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The prompt is on the last line of the outer screen.
line() { $TMUX2 capture-pane -p | tail -1; }
cy() { $TMUX display -p '#{copy_cursor_y}'; }

$TMUX new -d -x40 -y6 'printf "aaa\nbbb\nccc\nddd\n"; sleep 100' || exit 1
$TMUX set -g status-keys emacs || exit 1
# The prompt of the search is on the status line (tmux 3.8 draws it in the pane).
$TMUX bind -T copy-mode C-s command-prompt -i -T search -p '(search down)' \
	'send-keys -X search-forward-incremental -- "%%"' || exit 1
$TMUX2 new -d -x40 -y6 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# $1: the key to send after the search text.
test_key() {
	$TMUX copy-mode || exit 1
	$TMUX send-keys -X history-top
	sleep 0.3
	$TMUX2 send-keys C-s
	sleep 0.3
	case "$(line)" in *"(search"*) ;; *) fail "$1: no prompt: $(line)" ;; esac
	$TMUX2 send-keys -l ccc
	sleep 0.3
	[ "$(cy)" = 2 ] || fail "$1: incremental search did not move to ccc: $(cy)"
	$TMUX2 send-keys "$1"
	sleep 0.3
	case "$(line)" in *"(search"*) fail "$1: the prompt is still open: $(line)" ;; esac
	[ "$(cy)" = 2 ] || fail "$1: the key reached copy mode: cursor line $(cy)"
	$TMUX send-keys -X cancel
}

for key in Up Down Left Right PageUp PageDown; do
	test_key $key
done

# A text key does not close it, nor does a key that edits the text.
$TMUX copy-mode || exit 1
$TMUX2 send-keys C-s
sleep 0.3
$TMUX2 send-keys -l cc
$TMUX2 send-keys BSpace
sleep 0.3
case "$(line)" in *"(search"*) ;; *) fail "text keys closed the prompt: $(line)" ;; esac
$TMUX2 send-keys Escape
sleep 0.3
case "$(line)" in *"(search"*) fail "Escape did not close the prompt: $(line)" ;; esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
