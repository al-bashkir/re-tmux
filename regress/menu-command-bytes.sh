#!/bin/sh

# The command of a menu item is expanded as a format and run with its bytes
# that are not valid UTF-8 kept, as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The byte 0x80, not 0xff: the command parser of tmux 3.8 reads 0xff as end of file.
bad=$(printf 'a\200b')

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap 'rm -rf "$DIR"' 0 1 15

$TMUX new -d -x40 -y10 cat || fail "new"
$TMUX set -g status off || fail "set status"
$TMUX2 new -d -x40 -y10 -s a "env TERM=xterm-256color $TMUX -u attach" || fail "new outer"
sleep 1

# The menu opens on the client; the key f chooses the item, and its command
# makes a file with the bytes a, 0x80, b in the name.
$TMUX display-menu -x0 -y0 First f "run-shell \"touch '$DIR/m$bad'\"" || fail "display-menu"
i=0
while [ $i -lt 50 ]; do
	$TMUX2 capture-pane -p -t a | grep -q First && break
	sleep 0.1
	i=$((i + 1))
done
$TMUX2 send-keys f || fail "send-keys"
i=0
while [ $i -lt 50 ]; do
	[ -f "$DIR/m$bad" ] && break
	sleep 0.1
	i=$((i + 1))
done
[ -f "$DIR/m$bad" ] || fail "no file with the name 'm' and the bytes a 0x80 b (is the byte changed?)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
