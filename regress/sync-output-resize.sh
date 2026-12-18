#!/bin/sh

# A pane is resized while it has synchronized output on (DECSET 2026): the
# list of changed lines that the pane keeps for the end of the update is for
# the old height. When the update ends, the client shows what the pane has, as
# the screen of the pane does. Also, a pane that is killed while it has the
# synchronized output on, with the timeout of the update not yet run, does not
# stop the server when the timeout would have run.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
stop_server $TMUX2
stop_server $TMUX

D=$(mktemp -d)
trap "rm -rf $D; stop_server $TMUX2; stop_server $TMUX" 0 1 15

fail() { echo "$1"; exit 1; }
wait_go() { i=0; while [ ! -f $D/$1 ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; }

cat >$D/pane.sh <<EOF
wait_go() { while [ ! -f $D/go\$1 ]; do sleep 0.1; done; }
i=1
while [ \$i -le 8 ]; do
	printf 'unchanged-line-%d\r\n' \$i
	i=\$((i + 1))
done
touch $D/ready
wait_go 1
printf '\033[?2026h\033[4;1HXYZ-first'
touch $D/sent1
wait_go 2
printf '\033[?2026l'
touch $D/sent2
sleep 20
EOF

$TMUX new -d -x40 -y10 "sh $D/pane.sh" || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
wait_go ready
sleep 1

# The pane gets shorter in the update, and the update ends.
touch $D/go1
wait_go sent1
sleep 0.3
$TMUX split-window -d -v -t :.0 'sleep 100' || fail "split-window failed"
sleep 0.3
touch $D/go2
wait_go sent2
sleep 1

want=$($TMUX capturep -p -t :.0 | sed 's/ *$//')
got=$($TMUX2 capturep -p | sed -n 1,5p | sed 's/ *$//')
[ "$got" = "$want" ] || fail "screen after the resize: '$got' (wanted '$want')"
case "$want" in *XYZ-first*) ;; *) fail "the changed text is not in the pane: '$want'" ;; esac
[ "$($TMUX display -p -t :.0 '#{pane_height}')" = 5 ] || fail "the pane was not resized"

# The pane is killed in an update, and the timeout of the update passes.
stop_server $TMUX2
stop_server $TMUX
$TMUX new -d -x40 -y10 "printf 'aaa\r\n'; printf '\033[?2026h\033[1;1Hbbb'; sleep 20" || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d -v 'sleep 100' || exit 1
sleep 0.5
$TMUX kill-pane -t :.0 || fail "kill-pane failed"
sleep 1.5
[ "$($TMUX list-panes | wc -l)" -eq 1 ] || fail "the server does not answer after the timeout"

exit 0
