#!/bin/sh

# The style attribute dim=N or dim=N% dims the colours of a pane by N percent
# (tmux d92a479d2f, window-style and window-active-style). The text is drawn
# on an outer terminal that is a second server, and its colours are read back
# from capture-pane -e. The default colour is left alone when the terminal
# colours are not known.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
DIR=$(mktemp -d) || exit 1
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$DIR"
	exit 1
}

# Valid and invalid values.
$TMUX new -d -x40 -y5 "printf '\\033[38;2;200;100;50mXY\\033[0m Z\\033[31mR\\033[0m \\033[38;5;196mI\\033[0m\\n'; sleep 100" || exit 1
$TMUX set -g status off || fail "set status"
for v in dim=0 dim=50 dim=50% dim=100 fg=red,dim=25 Dim=10%; do
	$TMUX set -g window-active-style "$v" || fail "refused: $v"
	[ "$($TMUX show -gv window-active-style)" = "$v" ] || fail "not kept: $v"
done
for v in dim=x dim=101 dim=-5 dim=% dim=50%% dim=; do
	$TMUX set -g window-active-style "$v" 2>/dev/null && fail "accepted: $v"
done
$TMUX set -g window-active-style "" || fail "reset"

$TMUX2 new -d -x40 -y5 "env TERM=xterm-256color $TMUX attach" || fail "new outer"
sleep 1

ESC=$(printf '\033')
check() {
	$TMUX set -g window-active-style "$1" || fail "set $1"
	sleep 0.5
	$TMUX2 capture-pane -p -e >"$DIR/out" || fail "capture"
	grep -q -F "$ESC$2" "$DIR/out" || fail "$1: no '$2' in: $(head -n 1 "$DIR/out" | cat -v)"
}

# Colours of the text: 200,100,50; red (colour 1); colour 196.
check "dim=40" "[38;2;120;60;30mXY"
check "dim=40" "[38;2;76;0;0mR"
check "dim=40" "[38;2;153;0;0mI"
check "dim=50%" "[38;2;100;50;25mXY"
check "dim=100" "[38;2;0;0;0mXY"
check "dim=0" "[38;2;200;100;50mXY"
check "dim=40,bg=blue" "[48;2;0;0;76m"
check "fg=#ffffff,bg=#000000,dim=50" "[38;2;127;127;127m Z"
rm -rf "$DIR"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
