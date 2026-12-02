#!/bin/sh

# A client that makes the server start, but the server cannot create the
# socket, must report the error and exit with a failure status.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)

DIR=$(mktemp -d) || exit 1
trap "rm -rf $DIR" 0 1 15
SOCK=$DIR/missing/sock

OUT=$($TEST_TMUX -f/dev/null -S$SOCK new-session -d 2>&1)
RC=$?
case "$OUT" in
"error creating $SOCK"*) ;;
*) echo "$OUT"; exit 1 ;;
esac
[ "$RC" -eq 1 ] || { echo "exit status $RC, expected 1"; exit 1; }

exit 0
