#!/bin/sh

# Synchronized output (DECSET 2026): while it is on, the output of the pane is
# not sent to the client. It ends with the reset sequence, or after one second,
# and the pane is then drawn at once. The format synchronized_output_flag is 1
# in the meantime.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }
flag() { $TMUX display -p '#{synchronized_output_flag}'; }
# The text of the outer pane, which is what the client has drawn.
seen() { $TMUX2 capturep -p | tr -d ' \n'; }
wait_go() { i=0; while [ ! -f $D/$1 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; }

cat >$D/pane.sh <<EOF
wait_go() { while [ ! -f $D/go\$1 ]; do sleep 0.1; done; }
wait_go 0
printf '\033[?2026h'
printf 'AAA'
touch $D/sent1
wait_go 1
printf '\033[?2026l'
touch $D/sent2
wait_go 2
printf '\033[?2026hBBB'
touch $D/sent3
sleep 20
EOF

$TMUX new -d -x40 -y10 "sh $D/pane.sh" || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
touch $D/go0
wait_go sent1
sleep 0.3
[ "$(flag)" = 1 ] || fail "flag during sync: $(flag)"
[ "$(seen)" = "" ] || fail "output seen during sync: '$(seen)'"
[ "$($TMUX capturep -p | tr -d ' \n')" = AAA ] || fail "pane text lost"

# The reset sequence ends it.
touch $D/go1
wait_go sent2
sleep 0.5
[ "$(flag)" = 0 ] || fail "flag after reset: $(flag)"
[ "$(seen)" = AAA ] || fail "output after reset: '$(seen)'"

# The timeout ends it.
touch $D/go2
wait_go sent3
sleep 0.3
[ "$(flag)" = 1 ] || fail "flag during second sync: $(flag)"
[ "$(seen)" = AAA ] || fail "output during second sync: '$(seen)'"
sleep 1.5
[ "$(flag)" = 0 ] || fail "flag after timeout: $(flag)"
[ "$(seen)" = AAABBB ] || fail "output after timeout: '$(seen)'"

exit 0
