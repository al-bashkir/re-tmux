#!/bin/sh

# A job that does not use the default shell (run-shell, #()) is run with /bin/sh
# but keeps the SHELL variable of the environment.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

[ -x /bin/bash ] || { echo "no /bin/bash, skipped"; exit 0; }

SHELL=/bin/bash $TMUX new -d cat || exit 1
out=$($TMUX run-shell 'echo "[$SHELL]"')
[ "$out" = "[/bin/bash]" ] || fail "run-shell: $out"

$TMUX kill-server 2>/dev/null
exit 0
