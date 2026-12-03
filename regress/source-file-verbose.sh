#!/bin/sh

# source-file -v shows the commands of the file and, when the file has a
# source-file command, the commands of that file too.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15
cd $D || exit 1

echo "set -g @a 1" >b.conf
echo "source-file b.conf" >a.conf

$TMUX new -d || exit 1

out=$($TMUX source-file -v a.conf 2>&1)
case "$out" in
*"a.conf:1: source-file b.conf"*"b.conf:1: set-option -g @a 1"*) ;;
*) echo "nested: '$out'"; exit 1 ;;
esac

# Without -v nothing is shown.
out=$($TMUX source-file a.conf 2>&1)
[ -z "$out" ] || { echo "no -v: '$out'"; exit 1; }

exit 0
