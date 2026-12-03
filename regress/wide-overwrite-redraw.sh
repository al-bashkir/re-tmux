#!/bin/sh

# When a wide character is overwritten by a narrow one, the client redraws the
# line (it clears the other half too): what the client writes to its terminal
# for X over the second half of a wide character is not a lone X.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

D=$(mktemp -d)
OUT=$D/out
trap "rm -rf $D; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" 0 1 15

# The pane writes a wide character (U+3042) at the start of row 1, waits for
# the pipe, then writes X over its second half.
cat >$D/pane.sh <<'EOF'
printf '\033[2J\033[1;1H\343\201\202'
touch $D/ready
while [ ! -f $D/go ]; do sleep 0.1; done
printf '\033[1;2HX'
touch $D/done
sleep 20
EOF
D=$D
export D
LC_ALL=C.UTF-8 $TMUX new -d -x20 -y5 "D=$D sh $D/pane.sh" || exit 1
$TMUX set -g status off || exit 1
LC_ALL=C.UTF-8 $TMUX2 new -d -x20 -y5 "env LC_ALL=C.UTF-8 TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX2 pipe-pane -O "cat >$OUT" || exit 1
touch $D/go
i=0; while [ ! -f $D/done ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
sleep 1
# The old update was a lone X after a backspace, which left the first half.
grep -aq 'X' $OUT || { echo "no X written"; exit 1; }
if grep -aq "$(printf '\010')X" $OUT; then
	echo "lone X after a backspace: $(cat -v $OUT)"
	exit 1
fi
exit 0
