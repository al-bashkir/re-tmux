#!/bin/sh

# tmux 1508bec957 "Don't bother to send notifications to clients with
# CLIENT_EXIT": a control client that has been told to detach gets no
# notifications for what the rest of the same command list does.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap 'rm -f "$OUT"; $TMUX kill-server 2>/dev/null' 0 1 15

fail() { echo "$1"; cat "$OUT"; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

(printf 'detach-client ; new-window ; rename-window zzz ; split-window ; resize-pane -Z\n'
	sleep 1) | $TMUX -C attach >"$OUT" 2>&1

grep -q '^%exit' "$OUT" || fail "no %exit"
grep -q '^%window-add' "$OUT" && fail "%window-add after detach-client"
grep -q '^%window-renamed' "$OUT" && fail "%window-renamed after detach-client"
grep -q '^%layout-change' "$OUT" && fail "%layout-change after detach-client"
grep -q '^%window-pane-changed' "$OUT" && fail "%window-pane-changed after detach-client"

# The commands did run: the window exists.
[ "$($TMUX display -p -t:1 '#{window_name}')" = zzz ] || fail "the commands did not run"

exit 0
