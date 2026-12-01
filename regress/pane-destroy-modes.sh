#!/bin/sh

# A pane that is destroyed frees its modes without going through
# window_pane_reset_mode (tmux ba9faae8b6): the server stays up, the pane goes
# away once, and no pane-mode-changed hook runs for the pane that is going
# away. Cases: a mode with -k, copy mode, and a prompt of the mode that is
# open (copy mode search, choose-tree filter).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp) || exit 1
fail() {
	echo "$1"
	$TMUX2 capture-pane -p 2>/dev/null
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -f "$OUT"
	exit 1
}

$TMUX new -d -x80 -y30 cat || exit 1
$TMUX2 new -d -x80 -y30 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX set-hook -g pane-mode-changed "run-shell -b 'echo x >>$OUT'" || exit 1

# mk: a new window with two panes, shown by the client; id is the second pane.
mk() {
	w=$($TMUX neww -P -F '#{window_id}' cat) || fail "neww failed"
	id=$($TMUX splitw -P -F '#{pane_id}' -t "$w" cat) || fail "splitw failed"
	sleep 1
}

alive() {
	[ "$($TMUX display-message -p ok)" = ok ] || fail "$1: server not running"
	$TMUX list-panes -t "$w" -F '#{pane_id}' | grep -q "^$id\$" && fail "$1: pane $id still there"
	[ "$($TMUX list-panes -t "$w" | wc -l)" = 1 ] || fail "$1: wrong pane count"
	sleep 1
	[ "$(wc -l <"$OUT" | tr -d ' ')" = "$2" ] || fail "$1: $(wc -l <"$OUT") hook runs, want $2"
}

# Control: the hook runs when copy mode is left, so that the counts below mean something.
mk
$TMUX copy-mode -t "$id" || exit 1
$TMUX send-keys -t "$id" -X cancel || exit 1
sleep 1
[ "$(wc -l <"$OUT" | tr -d ' ')" = 2 ] || fail "control: hook runs: $(wc -l <"$OUT"), want 2"
$TMUX kill-window -t "$w"
: >"$OUT"

# A mode with -k.
mk
$TMUX choose-tree -k -t "$id" || exit 1
sleep 1
: >"$OUT"
$TMUX kill-pane -t "$id" || fail "kill-pane in a -k mode failed"
alive "mode -k" 0
$TMUX kill-window -t "$w"

# Copy mode, with a mode below it.
mk
$TMUX copy-mode -t "$id" || exit 1
$TMUX choose-buffer -t "$id" || exit 1
sleep 1
: >"$OUT"
$TMUX kill-pane -t "$id" || fail "kill-pane in copy mode failed"
alive "copy mode" 0
$TMUX kill-window -t "$w"

# Copy mode with its search prompt open.
mk
$TMUX select-pane -t "$id"
$TMUX copy-mode -t "$id" || exit 1
$TMUX2 send-keys C-s || exit 1
sleep 1
$TMUX2 capture-pane -p | grep -q 'search' || fail "no search prompt"
: >"$OUT"
$TMUX kill-pane -t "$id" || fail "kill-pane with a search prompt failed"
alive "copy mode search prompt" 0
$TMUX2 send-keys x Enter || exit 1
sleep 1
[ "$($TMUX display-message -p ok)" = ok ] || fail "server stopped after the prompt closed"
$TMUX kill-window -t "$w"

# choose-tree with its filter prompt open.
mk
$TMUX select-pane -t "$id"
$TMUX choose-tree -t "$id" || exit 1
sleep 1
$TMUX2 send-keys f || exit 1
sleep 1
$TMUX2 capture-pane -p | grep -qF '(filter)' || fail "no filter prompt"
: >"$OUT"
$TMUX kill-pane -t "$id" || fail "kill-pane with a filter prompt failed"
alive "choose-tree filter prompt" 0
$TMUX2 send-keys x Enter || exit 1
sleep 1
[ "$($TMUX display-message -p ok)" = ok ] || fail "server stopped after the filter closed"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
rm -f "$OUT"
exit 0
