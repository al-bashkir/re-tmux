#!/bin/sh

# Fails on tmux 3.8 on purpose: an assignment after ";" drops the commands there.

# Commands stay when an assignment follows them on the same line.

PATH=/bin:/usr/bin
TERM=screen
LANG=C.UTF-8

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
. ./regress-common.inc
$TMUX kill-server 2>/dev/null

TMP=$(mktemp) || exit 1
trap 'rm -f "$TMP"' 0 1 15

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

cat <<'EOF' >"$TMP"
set -g @a one ; FOO=bar
set -g @b two ; FOO=baz ; set -g @c three
EOF

$TMUX -f/dev/null new-session -d 'exec sleep 100' || exit 1
$TMUX source-file "$TMP" || exit 1
v=$($TMUX display-message -p '#{@a}:#{@b}:#{@c}')
[ "$v" = "one:two:three" ] || fail "commands lost: $v"
v=$($TMUX show-environment -g FOO)
[ "$v" = "FOO=baz" ] || fail "assignment: $v"

$TMUX kill-server 2>/dev/null
exit 0
