#!/bin/sh

# display-message -a prints each format as KEY=VALUE. A value with a byte that
# is not valid UTF-8 keeps its bytes, as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

bad=$(printf 'x\377y')

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap 'rm -rf "$DIR"' 0 1 15
mkdir "$DIR/$bad" || exit 1

$TMUX new -d -s s1 -c "$DIR/$bad" 'sleep 100' || fail "new -c"
$TMUX display -a -t s1 >"$DIR/all" || fail "display -a"
got=$(grep -a '^session_path=' "$DIR/all")
[ "$got" = "session_path=$DIR/$bad" ] ||
	fail "display -a: got '$(printf '%s' "$got" | od -c | head -3)', want session_path=DIR/x<0xff>y"

$TMUX kill-server 2>/dev/null
exit 0
