#!/bin/sh

# A pane can ask for the size of the window in pixels and in cells (CSI 14 t,
# 15 t, 16 t, 18 t and 19 t). A window operation with parameters that it skips
# (CSI 3, 4, 8, 9 and 10 t), one that has no parameter left, and a list of
# operations in one sequence give the same replies as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT $OUT.want" 0 1 15

# The pane sends the queries and keeps what it reads until dd is stopped. A
# marker (the reply to a status query) follows each group.
Q='\033[14t\033[15t\033[16t\033[18t\033[19t'
Q=$Q'\033[5n'				# marker
Q=$Q'\033[3;1t\033[18t'			# 3 needs two more parameters
Q=$Q'\033[3;1;2t\033[18t'		# and has them here
Q=$Q'\033[4;1;2;18t'			# 4 has them, then 18 asks
Q=$Q'\033[8;1;2;19t'
Q=$Q'\033[9;1;18t'			# 9 and 10 take one
Q=$Q'\033[10;1;19t'
Q=$Q'\033[9t\033[18t'			# 9 has none: nothing is read
Q=$Q'\033[1;2;5;6;7;11;13;20;21;24;18t'	# skipped operations
Q=$Q'\033[22;0;23;0;18t'		# push and pop of the title
Q=$Q'\033[22t\033[23t\033[18t'		# no parameter: nothing is done
Q=$Q'\033[99;18t'			# unknown operation
Q=$Q'\033[18;19;14t'			# a list of three
Q=$Q'\033[5n'
$TMUX new -d -x80 -y24 "stty raw -echo; printf '$Q'; timeout --foreground 3 dd bs=1 count=1000 of=$OUT 2>/dev/null" || exit 1
sleep 4
$TMUX kill-server 2>/dev/null

C='\033[8;24;80t'	# the size in cells
D='\033[9;24;80t'
W='\033[4;768;1280t\033[5;768;1280t\033[6;32;16t'"$C$D"'\033[0n'
W=$W"$C$C$C"				# 3, 3 and 4
W=$W"$D$C$D"				# 8, 9 and 10
W=$W"$C$C$C$C$C"			# 9 with none, skipped, title, none, unknown
W=$W"$C$D"'\033[4;768;1280t\033[0n'	# the list of three
printf "$W" >$OUT.want
cmp -s $OUT $OUT.want || { od -c $OUT; echo "want:"; od -c $OUT.want; exit 1; }
exit 0
