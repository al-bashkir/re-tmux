#!/bin/sh

# The cause of an error in the config file keeps its bytes that are not valid
# UTF-8 when a control client gets it (%config-error), as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# The byte 0x80, not 0xff: the config parser of tmux 3.8 reads 0xff as end of file.
bad=$(printf 'x\200y')

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap 'rm -rf "$DIR"' 0 1 15

# The command of the config file fails with the bytes in its error. The server
# keeps the cause until a client attaches.
printf 'load-buffer /nonexistent/%s\n' "$bad" >"$DIR/conf" || exit 1
$TEST_TMUX -f "$DIR/conf" -Ltest new -d -x40 -y10 -s main cat || fail "new"

# The control client gets the cause when it attaches.
$TMUX -C attach </dev/null >"$DIR/out" 2>&1
LC_ALL=C grep -qaF "%config-error $DIR/conf:1: No such file or directory: /nonexistent/$bad" "$DIR/out" ||
	fail "no %config-error with 'x<0x80>y': $(LC_ALL=C grep -a config-error "$DIR/out" | head -3 | od -c | head -6)"

$TMUX kill-server 2>/dev/null
exit 0
