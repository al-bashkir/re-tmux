#!/bin/sh

. ./regress-common.inc

# #{config_files} lists the loaded configuration files separated by commas,
# with no comma after the last one.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp -d) || exit 1
trap 'rm -f "$TMP/a.conf" "$TMP/b.conf"; rmdir "$TMP"' 0
: > "$TMP/a.conf"
: > "$TMP/b.conf"

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX -f/dev/null new -d -x80 -y24 || exit 1
got=$($TMUX display -p '#{config_files}')
[ "$got" = /dev/null ] || fail "one file: '$got', expected '/dev/null'"
stop_server $TMUX

$TMUX -f"$TMP/a.conf" -f"$TMP/b.conf" new -d -x80 -y24 || exit 1
got=$($TMUX display -p '#{config_files}')
want="$TMP/a.conf,$TMP/b.conf"
[ "$got" = "$want" ] || fail "two files: '$got', expected '$want'"

$TMUX kill-server 2>/dev/null
exit 0
