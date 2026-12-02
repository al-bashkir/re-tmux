#!/bin/sh

# A click of the first button on the text of an incremental prompt (the search
# prompt of copy mode) moves the cursor to the character under it, as in the
# other prompts: the next key is typed at that place and the search is made
# again with the new text.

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

$TMUX new -d -x40 -y6 'printf "aaa\nbbb\nccc\nddd\n"; sleep 100' || exit 1
$TMUX set -g status-keys emacs || exit 1
$TMUX set -g mouse on
$TMUX set -s escape-time 0
$TMUX bind -T copy-mode C-s command-prompt -i -T search -p '(s)' \
	'send-keys -X search-forward-incremental -- "%%"' || exit 1
$TMUX2 new -d -x40 -y6 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# A click (press and release) at column $1 and row $2, from 1.
click() {
	$TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' "$1" "$2" "$1" "$2")"
	sleep 0.3
}

$TMUX copy-mode || exit 1
$TMUX2 send-keys C-s
sleep 0.3
case "$(line)" in "(s)"*) ;; *) fail "no prompt: $(line)" ;; esac
$TMUX2 send-keys -l abcd
sleep 0.3
case "$(line)" in "(s) abcd"*) ;; *) fail "text not typed: $(line)" ;; esac

# The text starts in column 5 (after "(s) "): the click on column 7 is on the c.
click 7 6
$TMUX2 send-keys -l X
sleep 0.3
case "$(line)" in "(s) abXcd"*) ;; *) fail "the click did not move the cursor: $(line)" ;; esac

# A click past the end of the text puts the cursor at the end.
click 30 6
$TMUX2 send-keys -l Y
sleep 0.3
case "$(line)" in "(s) abXcdY"*) ;; *) fail "click past the text: $(line)" ;; esac

$TMUX2 send-keys C-g
sleep 0.3
case "$(line)" in *"(s)"*) fail "C-g did not close the prompt: $(line)" ;; esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ -z "$(ls server-panic-*.txt 2>/dev/null)" ] || fail "a panic"
exit 0
