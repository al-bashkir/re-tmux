#!/bin/sh

# A job (run-shell, #()) gets PWD set to its start directory, as a pane does,
# so a shell keeps the path of a symbolic link.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15
mkdir "$D/real" && ln -s "$D/real" "$D/link" || exit 1

# The server finds the home directory in its own environment.
HOME=$D/real $TMUX new -d cat || exit 1
out=$($TMUX run-shell -c "$D/link" 'echo "[$PWD]"')
[ "$out" = "[$D/link]" ] || { echo "run-shell: $out"; exit 1; }

# A directory that does not exist falls back to the home directory.
out=$($TMUX run-shell -c "$D/none" 'echo "[$PWD]"')
[ "$out" = "[$D/real]" ] || { echo "fallback: $out"; exit 1; }

exit 0
