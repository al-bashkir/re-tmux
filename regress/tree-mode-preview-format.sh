#!/bin/sh

# The preview indicators in tree mode follow the window option
# tree-mode-preview-format (default: index and name of the window, or index
# and title of the pane) and tree-mode-preview-style; an empty format draws no
# indicator.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
screen() { $TMUX2 capture-pane -p | sed 's/ *$//'; }
# Open the tree of the session, look at the preview, and close it.
preview() {
	$TMUX choose-tree -s || exit 1
	sleep 1
	screen
	$TMUX2 capture-pane -p -e
	$TMUX send-keys q
}

$TMUX new -d -x70 -y24 -n alpha cat || exit 1
$TMUX new-window -d -n beta cat || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x70 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

[ -n "$($TMUX show -gwv tree-mode-preview-style)" ] || fail "no tree-mode-preview-style"
case "$($TMUX show -gwv tree-mode-preview-format)" in
*pane_format*window_name*) ;;
*) fail "tree-mode-preview-format: $($TMUX show -gwv tree-mode-preview-format)" ;;
esac

out=$(preview)
case "$out" in *'│ 0:alpha │'*'│ 1:beta │'*) ;; *) fail "default labels: $out" ;; esac

$TMUX set -w -t :0 tree-mode-preview-format 'X#{window_index}' || exit 1
out=$(preview)
case "$out" in *'│ X0 │'*'│ 1:beta │'*) ;; *) fail "format of window 0: $out" ;; esac
case "$out" in *alpha*) fail "old label of window 0: $out" ;; esac

$TMUX set -w -t :1 tree-mode-preview-format '' || exit 1
out=$(preview)
case "$out" in *beta*) fail "label of window 1 with an empty format: $out" ;; esac
case "$out" in *'│ X0 │'*) ;; *) fail "format of window 0, second time: $out" ;; esac

$TMUX set -w -t :0 tree-mode-preview-style 'fg=red' || exit 1
out=$(preview)
case "$out" in *'[31mX0'*) ;; *) fail "style of window 0: $out" ;; esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
