#!/bin/sh

# The commands of a prompt that are in { } on separate lines are separate
# groups, also in the copy that has the answer put in. When a command fails,
# the later commands of its group do not run, and the next group runs.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$D"
	exit 1
}

$TMUX new -d -x80 -y24 cat || exit 1
# The keys of the test reach the client of the inner server through this one.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# wait_for OPTION WANT: wait until the option has the value.
wait_for()
{
	i=0
	while [ $i -lt 50 ]; do
		[ "$($TMUX show -gv "$1")" = "$2" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "$1: '$($TMUX show -gv "$1")', expected '$2'"
}

cat >"$D/lines.conf" <<'EOF'
command-prompt -b -I x {
  set -g @a "[%1]"
  set -g @b "(%1)"
}
EOF
$TMUX source-file "$D/lines.conf" || fail "source-file failed: lines"
sleep 0.5
$TMUX2 send-keys Enter
wait_for @a '[x]'
wait_for @b '(x)'

cat >"$D/error.conf" <<'EOF'
set -g @e3 none
command-prompt -b -I y {
  set -g @e1 "1%1" ; set -g nosuchoption 1 ; set -g @e2 "2%1"
  set -g @e3 "3%1"
}
EOF
$TMUX source-file "$D/error.conf" || fail "source-file failed: error"
sleep 0.5
$TMUX2 send-keys Enter
wait_for @e3 3y
[ "$($TMUX show -gv @e1)" = "1y" ] || fail "@e1: '$($TMUX show -gv @e1)'"
[ -z "$($TMUX show -gqv @e2)" ] || fail "@e2 ran: '$($TMUX show -gqv @e2)'"

rm -rf "$D"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
