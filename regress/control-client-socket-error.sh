#!/bin/sh

# A control client that cannot create the socket exits before it has
# control state; the server side must cope and the client must report the
# error.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)

DIR=$(mktemp -d) || exit 1
trap "rm -rf $DIR" 0 1 15
SOCK=$DIR/missing/sock

OUT=$($TEST_TMUX -f/dev/null -S$SOCK -C new-session </dev/null 2>&1)
case "$OUT" in
"%exit error creating $SOCK"*) ;;
*) echo "$OUT"; exit 1 ;;
esac

exit 0
