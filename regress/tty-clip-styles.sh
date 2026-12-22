#!/bin/sh

# Fails on tmux 3.8 on purpose: it gives the spaces before a cut wide character its style.

# A floating pane cuts a wide character in reverse video. The client keeps the style of the
# visible half, and the blanks before it keep their own style.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"

cleanup()
{
	stop_server $TMUX2
	stop_server $TMUX
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

stop_server $TMUX2
stop_server $TMUX
# The wide character is in columns 10 and 11.
$TMUX new-session -d -x40 -y10 \
    "printf 'ab        \\033[7m\\344\\270\\255\\033[0mxx'; sleep 100" ||
    fail "new-session failed"
$TMUX set -g status off || fail "set failed"
$TMUX2 new-session -d -x40 -y10 "env TERM=screen $TMUX -u attach" ||
    fail "outer new-session failed"
$TMUX2 set -g status off || fail "set failed"
wait_for_text 'xx' $TMUX2 capture-pane -p || exit 1
# The left border of the floating pane is in column 11.
$TMUX new-pane -d -x10 -y5 -X11 -Y0 'sleep 100' || fail "new-pane failed"
sleep 1
$TMUX refresh-client -t "$($TMUX list-clients -F '#{client_name}')" ||
    fail "refresh-client failed"
sleep 1

# Line 2 of the pane has the border of the floating pane beside the text.
got=$($TMUX2 capture-pane -p -e -S0 -E0 | sed -n l)
want=$(printf 'ab        \033[7m ' | sed -n l)
case $got in
"${want%\$}"*) ;;
*) fail "line is $got" ;;
esac

exit 0
