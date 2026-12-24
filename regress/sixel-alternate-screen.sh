#!/bin/sh

# A sixel image on the main screen is saved when the pane goes to the alternate
# screen and comes back when it leaves it. On the alternate screen the outer
# terminal gets no image of the main screen; an image made there is dropped
# when the pane leaves the alternate screen.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

D=$(mktemp -d)
OUT=$D/out
trap "rm -rf $D; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }
# count file pattern
count() { grep -ac "$2" "$1"; }
# step n: wait for the pane to finish step n
wait_for() { i=0; while [ ! -f $D/$1 ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done; }

# Main image (red) and an alternate screen image (green), in the pane script.
cat >$D/pane.sh <<EOF
wait_go() { while [ ! -f $D/go\$1 ]; do sleep 0.1; done; }
wait_go 0
printf '\033P0;1q"1;1;4;3#0;2;100;0;0#0~~~~-----~~~~\033\\\\'
touch $D/done1
wait_go 1
printf '\033[?1049h\033[H'
printf '\033P0;1q"1;1;5;3#0;2;0;100;0#0~~~~~-----~~~~~\033\\\\'
touch $D/done2
wait_go 2
printf '\033[?1049l'
touch $D/done3
sleep 10
EOF
$TMUX -f/dev/null new -d -x40 -y10 "sh $D/pane.sh" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -as terminal-features ',*:kittygraphics@' || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX -T sixel attach" || exit 1
sleep 1
$TMUX2 pipe-pane -O "cat >$OUT" || exit 1

touch $D/go0
wait_for done1
sleep 1
main1=$(count $OUT '1q"1;1;4;3')
[ "$main1" = 1 ] || fail "main image: $main1, want 1"

touch $D/go1
wait_for done2
sleep 1
main2=$(count $OUT '1q"1;1;4;3')
alt2=$(count $OUT '1q"1;1;5;3')
[ "$alt2" = 1 ] || fail "alternate image: $alt2, want 1"
[ "$main2" = 1 ] || fail "main image redrawn on the alternate screen: $main2, want 1"

touch $D/go2
wait_for done3
sleep 1
main3=$(count $OUT '1q"1;1;4;3')
alt3=$(count $OUT '1q"1;1;5;3')
[ "$main3" = 2 ] || fail "main image after leaving: $main3, want 2"
[ "$alt3" = 1 ] || fail "alternate image after leaving: $alt3, want 1"

exit 0
