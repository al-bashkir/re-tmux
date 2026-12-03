#!/bin/sh

# A pane can ask for the cursor style (DECRQSS), for the blinking state of the
# cursor (DECRQM ?12) and for the paste, focus and mouse modes (DECRQM ?2004,
# ?1004 and ?1006). DECSCUSR 0 goes back to the default blinking state.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

# The pane sends the queries and keeps what it reads until dd is stopped.
Q='\033P$qm\033\\'			# not a known DECRQSS
Q=$Q'\033P$q q\033\\'			# default style
Q=$Q'\033[?12$p'			# default blinking state
Q=$Q'\033[2 q\033P$q q\033\\\033[?12$p'	# steady block
Q=$Q'\033[5 q\033P$q q\033\\\033[?12$p'	# blinking bar
Q=$Q'\033[0 q\033[?12$p'		# default again
Q=$Q'\033[?2004$p\033[?2004h\033[?2004$p'
Q=$Q'\033[?1004$p\033[?1004h\033[?1004$p'
Q=$Q'\033[?1006$p\033[?1006h\033[?1006$p'
$TMUX new -d -x80 -y24 "stty raw -echo; printf '$Q'; timeout --foreground 3 dd bs=1 count=1000 of=$OUT 2>/dev/null" || exit 1
sleep 4
$TMUX kill-server 2>/dev/null

R='\033P0$r\033\\'
R=$R'\033P1$r q0 q\033\\'
R=$R'\033[?12;2$y'
R=$R'\033P1$r q2 q\033\\\033[?12;2$y'
R=$R'\033P1$r q5 q\033\\\033[?12;1$y'
R=$R'\033[?12;2$y'
R=$R'\033[?2004;2$y\033[?2004;1$y'
R=$R'\033[?1004;2$y\033[?1004;1$y'
R=$R'\033[?1006;2$y\033[?1006;1$y'
printf "$R" >$OUT.want
cmp -s $OUT $OUT.want || { od -c $OUT; echo "want:"; od -c $OUT.want; rm -f $OUT.want; exit 1; }
rm -f $OUT.want
exit 0
