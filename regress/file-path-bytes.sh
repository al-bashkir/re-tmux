#!/bin/sh

# The relative path of load-buffer and save-buffer is made absolute with the
# directory of the client. A directory name with a byte that is not valid
# UTF-8 keeps its bytes in that path, as tmux 3.8 does.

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
printf 'in-data' >"$DIR/$bad/in" || exit 1

$TMUX new -d 'sleep 100' || fail "new"
(cd "$DIR/$bad" && $TMUX load-buffer -b b1 in) || fail "load-buffer of a relative path"
got=$($TMUX show-buffer -b b1) || fail "show-buffer"
[ "$got" = in-data ] || fail "load-buffer: got '$got', want 'in-data'"
(cd "$DIR/$bad" && $TMUX save-buffer -b b1 out) || fail "save-buffer of a relative path"
cmp -s "$DIR/$bad/in" "$DIR/$bad/out" || fail "save-buffer: the copy is missing or differs"

$TMUX kill-server 2>/dev/null
exit 0
