#!/bin/sh

# A command run from the configuration file keeps TERM and TERM_PROGRAM of the
# environment of the server (it can use them to choose default-terminal).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
OUT=$(mktemp)
trap "rm -f $TMP $OUT" 0 1 15

cat <<EOF >$TMP
run-shell 'echo "\$TERM \$TERM_PROGRAM" >$OUT'
EOF

TERM=xterm TERM_PROGRAM=outer $TMUX -f$TMP new -d 'sleep 100' || exit 1
sleep 1
got=$(cat $OUT)
$TMUX kill-server 2>/dev/null
[ "$got" = "xterm outer" ] || { echo "got '$got'"; exit 1; }

exit 0
