#!/bin/sh

# When a synchronized update (DECSET 2026) ends, only the lines that changed
# during it are sent to the client, not the whole pane (tmux 565db46a19). The
# pane has eight lines of text; the update changes the fourth line and a
# second update (that ends with the timeout) changes the sixth. The bytes the
# client writes after each end have the new text and none of the lines that did
# not change. A scroll in the update marks the whole scroll region.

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
wait_go() { i=0; while [ ! -f $D/$1 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; }
# bytes written to the terminal since the last call
new_bytes() {
	size=$(wc -c <$D/out)
	tail -c +$((last + 1)) $D/out >$D/new
	last=$size
}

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
wait_go 3
printf '\033[?2026h\033[6;1HABC-second'
touch $D/sent3
wait_go 4
printf '\033[?2026h\033[10;1H\n\n'
touch $D/sent4
wait_go 5
printf '\033[?2026l'
touch $D/sent5
sleep 20
EOF

$TMUX new -d -x40 -y10 "sh $D/pane.sh" || exit 1
$TMUX set -g status off || exit 1
: >$D/out
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
$TMUX2 pipe-pane -O "cat >>$D/out" || exit 1
wait_go ready
sleep 1
last=$(wc -c <$D/out)

# One line changes.
touch $D/go1
wait_go sent1
sleep 0.5
touch $D/go2
wait_go sent2
sleep 0.5
new_bytes
grep -q 'XYZ-first' $D/new || fail "no changed text after the end of the update"
grep -q 'unchanged-line' $D/new && fail "unchanged lines sent after the end of the update: $(cat $D/new)"

# The timeout ends the second update.
touch $D/go3
wait_go sent3
sleep 0.3
new_bytes
grep -q 'ABC-second' $D/new && fail "text sent during the update"
sleep 1.5
new_bytes
grep -q 'ABC-second' $D/new || fail "no changed text after the timeout"
grep -q 'unchanged-line' $D/new && fail "unchanged lines sent after the timeout: $(cat $D/new)"
grep -q 'XYZ-first' $D/new && fail "line sent twice after the timeout"

# A scroll in an update: the screen is right at the end.
touch $D/go4
wait_go sent4
sleep 0.3
touch $D/go5
wait_go sent5
sleep 0.5
want=$($TMUX capturep -p | sed 's/ *$//')
got=$($TMUX2 capturep -p | sed 's/ *$//')
[ "$got" = "$want" ] || fail "screen after the scroll: '$got' (wanted '$want')"

exit 0
