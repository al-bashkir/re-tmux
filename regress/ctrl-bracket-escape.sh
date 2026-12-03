#!/bin/sh

# A terminal with extended keys sends C-[ as CSI 91;5u, a key other than
# Escape. It does what Escape does in copy mode (emacs: cancel; vi: clear the
# selection), in a menu, in a mode tree and at a prompt.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
cb() { $TMUX2 send-keys -l "$(printf '\033[91;5u')"; sleep 1; }

$TMUX -f/dev/null new -d -x40 -y10 cat || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1

# Copy mode, emacs keys.
$TMUX set -g mode-keys emacs || exit 1
$TMUX copy-mode || exit 1
cb
[ "$($TMUX display -p '#{pane_in_mode}')" = 0 ] || fail "emacs copy mode: C-[ did not cancel"

# Copy mode, vi keys: clears the selection, stays in the mode.
$TMUX set -g mode-keys vi || exit 1
$TMUX copy-mode || exit 1
$TMUX send -X begin-selection || exit 1
[ "$($TMUX display -p '#{selection_active}')" = 1 ] || fail "no selection"
cb
[ "$($TMUX display -p '#{selection_active}')" = 0 ] || fail "vi copy mode: C-[ did not clear the selection"
$TMUX send -X cancel

# Menu.
$TMUX display-menu -O 'One' o {} &
sleep 1
$TMUX2 capture-pane -p | grep -q One || fail "no menu"
cb
$TMUX2 capture-pane -p | grep -q One && fail "menu: C-[ did not close it"
wait

# Mode tree.
$TMUX choose-tree -Z || exit 1
sleep 1
cb
[ "$($TMUX display -p '#{pane_in_mode}')" = 0 ] || fail "mode tree: C-[ did not leave it"

# Command prompt.
$TMUX command-prompt -b -p x 'set -g @v 1' || exit 1
sleep 1
cb
$TMUX2 capture-pane -p | tail -1 | grep -q '^x' && fail "prompt: C-[ did not close it"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
