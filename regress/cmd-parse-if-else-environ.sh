#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 makes assignments in branches that are not taken.
#
# An assignment in a %elif or %else is made only when no branch before it was taken.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp) || exit 1
trap '$TMUX kill-server 2>/dev/null; rm -f $TMP' 0 1 15
cat <<'EOT' >$TMP
%if 1
set -g @x x
%elif 0
set -g @x x
%else
A=no
%endif
%if 1
set -g @x x
%elif 1
B=no
%endif
%if 0
set -g @x x
%elif 1
C=yes
%elif 1
D=no
%else
E=no
%endif
%if 0
set -g @x x
%elif 0
F=no
%elif 1
set -g @x x
%else
%hidden G=no
%endif
%if 0
set -g @x x
%elif 0
set -g @x x
%else
H=yes
%endif
set -g @all "$A$B$C$D$E$F$G$H"
EOT

$TMUX -f/dev/null new -d || exit 1
$TMUX source $TMP || exit 1
out=$($TMUX show -gv @all)
[ "$out" = yesyes ] || {
	echo "assigned: '$out'"
	exit 1
}
exit 0
