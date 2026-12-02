#!/bin/sh

# pane_start_command_list is the command of the pane with each argument in
# single quotes, so a shell reads the same arguments back, whatever is in them
# (quotes, #, braces, newlines, $(...)). It is empty for a pane with no
# command, and pane_pid is empty for a pane with no process.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 0.3

TMP=$(mktemp -d) || exit 1
trap 'rm -rf "$TMP"; $TMUX kill-server 2>/dev/null' 0 1 15

fail() { echo "$1"; exit 1; }

NL='
'
$TMUX new -d -x80 -y24 sh -c 'sleep 100' x "a b" "c'd" 'e#{pane_id}' '{}' '}{' '#[bg=red]' \
    "f${NL}g" '$(touch '"$TMP"'/ran)' '`touch '"$TMP"'/ran`' '' "'" || exit 1

# The text, with the arguments in single quotes.
# (display-message shows the newline as an underscore.)
want="'sh' '-c' 'sleep 100' 'x' 'a b' 'c'\\''d' 'e#{pane_id}' '{}' '}{' '#[bg=red]' 'f_g'"
want="$want '\$(touch $TMP/ran)' '\`touch $TMP/ran\`' '' ''\\'''"
out=$($TMUX display -p '#{pane_start_command_list}')
[ "$out" = "$want" ] || fail "text: $out"

# A shell reads the arguments back.
$TMUX run-shell "set -- #{pane_start_command_list}; for a; do printf '[%s]' \"\$a\"; done >'$TMP/args'" ||
    fail "run-shell 3"
[ ! -e "$TMP/ran" ] || fail "a command in an argument ran"
[ "$(cat "$TMP/args"; echo x)" = "[sh][-c][sleep 100][x][a b][c'd][e#{pane_id}][{}][}{][#[bg=red]][f${NL}g][\$(touch $TMP/ran)][\`touch $TMP/ran\`][][']x" ] ||
    fail "arguments: $(cat "$TMP/args")"

# Bytes that are not UTF-8 are kept.
id=$($TMUX new-window -d -P -F '#{pane_id}' sh -c 'sleep 100' x "$(printf 'a\377b')" "$(printf 'z\303')") ||
    fail "new-window with bytes"
printf '[sh][-c][sleep 100][x][a\377b][z\303]' >"$TMP/want"
$TMUX run-shell -t "$id" "set -- #{pane_start_command_list}; printf '[%s]' \"\$@\" >'$TMP/bytes'" || fail "run-shell 4"
cmp "$TMP/bytes" "$TMP/want" || fail "bytes that are not UTF-8 changed"

# No command: empty.
$TMUX new-window -d 2>/dev/null || exit 1
out=$($TMUX display -p -t :2 '[#{pane_start_command_list}]')
[ "$out" = "[]" ] || fail "no command: $out"

# No process: no pid.
$TMUX new-window -E -d || fail "new-window -E"
out=$($TMUX display -p -t :3 '[#{pane_pid}][#{pane_start_command_list}]')
[ "$out" = "[][]" ] || fail "empty pane: $out"
[ -n "$($TMUX display -p -t :0 '#{pane_pid}')" ] || fail "pane with a process has no pid"

$TMUX display-message -p ok >/dev/null || fail "server stopped"
exit 0
