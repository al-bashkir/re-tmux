#!/bin/sh

# source-file stops when files nest too deep (a file that sources itself).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

dir=$(mktemp -d) || exit 1
echo "source-file $dir/loop.conf" >"$dir/loop.conf"

$TMUX new -d cat || exit 1
got=$($TMUX source-file "$dir/loop.conf" 2>&1)
$TMUX kill-server 2>/dev/null
rm -rf "$dir"

case "$got" in
*"too many nested files"*) exit 0 ;;
esac
echo "got: $got"
exit 1
