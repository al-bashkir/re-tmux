#!/bin/sh

# A style with every attribute set is longer than 256 bytes when it is turned
# back into a string (format_draw does this for the log). The buffer must hold
# it, and the server must not crash while it draws the status line.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="$TEST_TMUX -Ltest2 -f/dev/null"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX new -d -s s1 -x80 -y24 'exec sleep 1000' || exit 1
$TMUX set -g status-left '#[fg=colour1,bg=colour2,us=colour3,acs,bright,dim,underscore,blink,reverse,hidden,italics,strikethrough,double-underscore,curly-underscore,dotted-underscore,dashed-underscore,overline,range=user|aaaaaaaaaaaaaaaa,align=absolute-centre,list=on,fill=colour200,width=4294967295,pad=4294967295]OVERLONG-STYLE#[default]' || exit 1
$TMUX2 new -d -s out -x80 -y24 "$TMUX attach -t s1" || exit 1
sleep 1
$TMUX refresh-client -S 2>/dev/null
sleep 1
out=$($TMUX display-message -p alive 2>&1)
$TMUX2 kill-server 2>/dev/null
$TMUX kill-server 2>/dev/null
[ "$out" = "alive" ] || { echo "got: $out"; exit 1; }
exit 0
