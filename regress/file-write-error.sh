#!/bin/sh

# A write that fails in the client is reported to the server, so the command
# fails with the error (tmux 1729bb8e8a "If writing a file fails, propagate the
# error to the server via a new message", GitHub issue 5451). /dev/full takes
# the file but refuses every byte with ENOSPC.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

[ -w /dev/full ] || { echo "no /dev/full: skipped"; exit 0; }

DIR=$(mktemp -d) || exit 1
trap 'rm -rf "$DIR"' 0 1 15
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set-buffer -b b1 'hello world' || exit 1

# A file that cannot take the data: rc 1 and the message of the error.
out=$($TMUX save-buffer -b b1 /dev/full 2>&1)
rc=$?
[ "$rc" = 1 ] || fail "save-buffer /dev/full: rc $rc, expected 1"
case "$out" in
*"No space left on device"*) ;;
*) fail "save-buffer /dev/full: message '$out'" ;;
esac

# Standard output that cannot take the data.
out=$($TMUX save-buffer -b b1 - 2>&1 >/dev/full)
rc=$?
[ "$rc" = 1 ] || fail "save-buffer - to /dev/full: rc $rc, expected 1"

# A file that can be written still works, with write and with append, and the
# command ends with no error.
$TMUX save-buffer -b b1 "$DIR/out" || fail "save-buffer to a file failed"
[ "$(cat "$DIR/out")" = 'hello world' ] || fail "file has '$(cat "$DIR/out")'"
$TMUX save-buffer -a -b b1 "$DIR/out" || fail "save-buffer -a failed"
[ "$(cat "$DIR/out")" = 'hello worldhello world' ] || fail "appended file has '$(cat "$DIR/out")'"
[ "$($TMUX save-buffer -b b1 -)" = 'hello world' ] || fail "save-buffer - to the terminal"

# The server is still there and takes more commands.
$TMUX has-session || fail "server gone"

$TMUX kill-server 2>/dev/null
exit 0
