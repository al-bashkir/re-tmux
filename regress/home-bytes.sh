#!/bin/sh

# A HOME with a byte that is not valid UTF-8 keeps its bytes: the server
# expands ~/ in a file path with it, as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

bad=$(printf 'a\377b')

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap 'rm -rf "$DIR"' 0 1 15
mkdir "$DIR/$bad" || exit 1
printf 'home-data' >"$DIR/$bad/home-bytes-in" || exit 1

# The server gets the HOME of the client that starts it.
HOME="$DIR/$bad" $TMUX new -d 'sleep 100' || fail "new"
$TMUX load-buffer -b b1 '~/home-bytes-in' || fail "load-buffer ~/home-bytes-in"
got=$($TMUX show-buffer -b b1) || fail "show-buffer"
[ "$got" = home-data ] || fail "load-buffer: got '$got', want 'home-data'"

$TMUX kill-server 2>/dev/null
exit 0
