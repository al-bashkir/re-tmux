#!/bin/sh

# A pane under an open menu still shows its output around the menu, and
# the output does not draw over the menu.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

# wait_for COMMAND: run COMMAND until it succeeds, at most 10 s.
wait_for() {
	n=0
	until eval "$1"; do
		[ $n -lt 100 ] || break
		sleep 0.1
		n=$((n + 1))
	done
}

# The pane waits for the menu, then fills its screen with Z.
$TMUX -f/dev/null new -d -x40 -y10 \
	"$TMUX wait-for go; i=0; while [ \$i -lt 400 ]; do printf Z; i=\$((i+1)); done; sleep 100" || exit 1
$TMUX2 -f/dev/null new -d -x40 -y11 "env TERM=xterm-256color $TMUX -u attach" || exit 1
wait_for '[ -n "$($TMUX list-clients -F "#{client_name}" | head -1)" ]'
c=$($TMUX list-clients -F '#{client_name}' | head -1)
# display-menu waits until the menu closes, so run it in the background.
$TMUX display-menu -c "$c" -x0 -y0 First a '' Second b '' >/dev/null 2>&1 &
wait_for '$TMUX2 capture-pane -p | grep -q "First  (a)"'
$TMUX wait-for -S go
wait_for '$TMUX2 capture-pane -p | sed -n 2p | grep -q "First  (a).*ZZZZ"'
got=$($TMUX2 capture-pane -p | sed -n 2p)

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
wait
case "$got" in
*'First  (a)'*ZZZZ*) exit 0 ;;
esac
echo "line 2: [$got]"
exit 1
