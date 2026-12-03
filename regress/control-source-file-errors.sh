#!/bin/sh

. ./regress-common.inc

# In control mode the errors of source-file are %config-error lines and -v
# prints nothing.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15
printf 'set -g @a 1\nbogus-command\n' >"$D/f.conf"

$TMUX -f/dev/null new -d "sleep 5" || exit 1
(echo "source-file -v $D/f.conf"; sleep 1) | $TMUX -C attach >"$D/out"
$TMUX has || exit 1

grep -q "^%config-error $D/f.conf:2: unknown command: bogus-command\$" "$D/out" ||
	{ echo "no %config-error"; cat "$D/out"; exit 1; }
grep -q "set-option" "$D/out" && { echo "verbose output"; cat "$D/out"; exit 1; }

# There is no client while the configuration file of the server is read.
stop_server $TMUX
echo "source-file -v $D/f.conf" >"$D/boot.conf"
$TMUX -f"$D/boot.conf" new -d "sleep 5" || exit 1
$TMUX has || exit 1
exit 0
