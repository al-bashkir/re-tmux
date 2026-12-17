#!/bin/sh

# server-access: the name of a user or group that is not valid UTF-8 keeps its
# bytes: the error text has them as they are (they are not changed to the
# replacement character).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

# -u: the client takes UTF-8 whatever the environment says (a client that does
# not has the bytes that are not valid UTF-8 of its messages changed to _).
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -u -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# chk what want got
chk() { [ "$3" = "$2" ] || fail "$1: got '$3', want '$2'"; }

$TMUX new -d -x80 -y24 cat || exit 1

name=$(printf 'a\351b')
chk "unknown user" "$(printf 'unknown user: a\351b')" "$($TMUX server-access -a "$name" 2>&1)"
chk "unknown group" "$(printf 'unknown group: a\351b')" "$($TMUX server-access -a -g "$name" 2>&1)"
name=$(printf '\200')
chk "unknown user 200" "$(printf 'unknown user: \200')" "$($TMUX server-access -d "$name" 2>&1)"

$TMUX kill-server 2>/dev/null
exit 0
