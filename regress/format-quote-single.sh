#!/bin/sh

# The q|s modifier quotes a value with POSIX single quotes: the shell gets
# back the same value, and nothing in the value is expanded or run.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 0.3

TMP=$(mktemp -d) || exit 1
trap 'rm -rf "$TMP"; $TMUX kill-server 2>/dev/null' 0 1 15

fail() { echo "$1"; exit 1; }

$TMUX new -d -x80 -y24 sh -c 'sleep 100' 'a b' "c'd" 'e#{x}' 'f$(id)' || exit 1

# Fixed texts.
$TMUX set -g @v "a'b" || exit 1
[ "$($TMUX display -p '#{q|s:@v}')" = "'a'\\''b'" ] || fail "quote: $($TMUX display -p '#{q|s:@v}')"
$TMUX set -g @v '' || exit 1
[ "$($TMUX display -p '[#{q|s:@v}]')" = "['']" ] || fail "empty: $($TMUX display -p '[#{q|s:@v}]')"
$TMUX set -g @v "'''" || exit 1
[ "$($TMUX display -p '#{q|s:@v}')" = "''\\'''\\'''\\'''" ] || fail "quotes: $($TMUX display -p '#{q|s:@v}')"

# The shell reads back what was set, for values with quotes, #, braces,
# dollar signs, newlines and backquotes. The shell commands in them do not run.
for v in "a'b" '#{pane_id}' '#[bg=red]' '}{' '#{' '$(touch '"$TMP"'/ran)' '`touch '"$TMP"'/ran`' \
    "line1
line2" '%1 \n \\ "x" *?[a] ; | & < >' '#'; do
	$TMUX set -g @v "$v" || fail "set"
	rm -f "$TMP/out"
	$TMUX run-shell "printf %s #{q|s:@v} >'$TMP/out'" || fail "run-shell"
	got=$(cat "$TMP/out"; echo x)
	[ "$got" = "${v}x" ] || fail "value '$v' came back as '${got%x}'"
done
[ ! -e "$TMP/ran" ] || fail "a command in a value ran"

# The value is not expanded again, also with the other modifiers.
$TMUX set -g @v '#{pane_id}' || exit 1
[ "$($TMUX display -p '#{q|s:@v}')" = "'#{pane_id}'" ] || fail "no expansion: $($TMUX display -p '#{q|s:@v}')"
[ "$($TMUX display -p '#{E:@v}')" = "%0" ] || fail "E: control"

# A value that is not found gives nothing.
[ "$($TMUX display -p '[#{q|s:@nope}]')" = "[]" ] || fail "unset: $($TMUX display -p '[#{q|s:@nope}]')"

# Bytes that are not UTF-8 do not stop the server.
$TMUX set -g @v "$(printf 'a\377b')" 2>/dev/null
$TMUX display -p '#{q|s:@v}' >/dev/null 2>&1
$TMUX display-message -p ok >/dev/null || fail "server stopped"

exit 0
