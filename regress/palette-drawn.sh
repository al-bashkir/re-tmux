#!/bin/sh

# The palette of a pane and of a popup changes the colours that the client
# draws. Four windows of the inner server (one pane each) and a popup show a
# cell with the colour 200 of the 256 colour palette, and the outer server shows
# what the client of the inner server wrote:
# - window 0: OSC 4 sets the entry 200 to red (ff0000): the cell is drawn with
#   the RGB colour 255,0,0 (the panes of tmux have COLORTERM=truecolor, so the
#   client takes the terminal for one with RGB colours).
# - window 1: OSC 4 sets the entry and OSC 104 resets it: the cell is drawn with
#   200.
# - window 2: the option pane-colours of the pane sets the entry 200 to the
#   colour red: the cell is drawn with the colour 31.
# - window 3: the option sets the entry, OSC 4 changes it to red, OSC 104 resets
#   it: the cell is drawn with the entry of the option again (31).
# The popup shows the same cell as window 0, and a cell with the colour 201 that
# the global option pane-colours sets to the colour red.
# The override of clear makes tmux take the terminal for one that is not a
# VT100: the client of the inner server does not ask the outer terminal what it
# can do.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -LtestI$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestO$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
}
trap cleanup 0 1 15

stop_server $OUTER
stop_server $INNER

cell='\033[38;5;200mX\033[0m'
set_red='\033]4;200;rgb:ff/00/00\033\\'
reset='\033]104;200\033\\'

$INNER new-session -d -s inner -x20 -y3 \
	"printf '$set_red$cell'; exec sleep 100" || fail "new-session failed"
$INNER set-option -g status off || fail "set-option failed"
$INNER set-option -s terminal-overrides 'xterm-256color:clear=\Ec' ||
	fail "set-option terminal-overrides failed"
$INNER new-window -d "printf '$set_red$reset$cell'; exec sleep 100" ||
	fail "new-window 1 failed"
$INNER new-window -d "exec sleep 100" || fail "new-window 2 failed"
$INNER new-window -d "exec sleep 100" || fail "new-window 3 failed"
$INNER set-option -p -t inner:2 'pane-colours[200]' red ||
	fail "set-option 2 failed"
$INNER set-option -p -t inner:3 'pane-colours[200]' red ||
	fail "set-option 3 failed"
$INNER respawn-pane -k -t inner:2 "printf '$cell'; exec sleep 100" ||
	fail "respawn-pane 2 failed"
$INNER respawn-pane -k -t inner:3 "printf '$set_red$reset$cell'; exec sleep 100" ||
	fail "respawn-pane 3 failed"

$OUTER new-session -d -s outer -x20 -y3 \
	"env TERM=xterm-256color $INNER -u attach-session -t inner" ||
	fail "outer new-session failed"
$OUTER set-option -g status off || fail "outer set-option failed"

# The escape sequences of a line of the outer pane, as od writes them.
line()
{
	$OUTER capture-pane -p -e -t outer | sed -n "$1p" | od -An -c | tr -d ' \n'
}
# check LINE WANT NAME: the line starts with WANT (a printf format) in the end.
# With a fourth argument the line holds WANT somewhere (a popup has a style).
check()
{
	want=$(printf "$2" | od -An -c | tr -d ' \n')
	i=0
	while [ "$i" -lt 50 ]; do
		got=$(line "$1")
		case "$got" in
		"$want"*) return 0 ;;
		*"$want"*) [ -n "$4" ] && return 0 ;;
		esac
		sleep 0.1
		i=$((i + 1))
	done
	fail "$3: the line is '$got', not '$want'"
}

check 1 '\033[38;2;255;0;0mX' "window 0"
$INNER select-window -t inner:1 || fail "select-window 1 failed"
check 1 '\033[38;5;200mX' "window 1"
$INNER select-window -t inner:2 || fail "select-window 2 failed"
check 1 '\033[31mX' "window 2"
$INNER select-window -t inner:3 || fail "select-window 3 failed"
check 1 '\033[31mX' "window 3"

# The popup: no border, at the first column of the first line. Its palette takes
# the entry 201 from the global option, and OSC 4 changes the entry 200.
$INNER select-window -t inner:0 || fail "select-window 0 failed"
$INNER set-option -g 'pane-colours[201]' red || fail "set-option global failed"
$INNER display-popup -B -x 0 -y 0 -w 10 -h 2 \
	"printf '$set_red$cell\\n\\033[38;5;201mZ'; exec sleep 100" &
check 1 '\033[38;2;255;0;0m' "popup OSC 4" contains
check 2 '\033[31m' "popup option" contains

$INNER display-popup -C

# A bold colour of the first 8 takes the bright entry of the palette.
$INNER new-window -d "exec sleep 100" || fail "new-window 4 failed"
$INNER set-option -p -t inner:4 'pane-colours[1]' colour200 || fail "set 4a failed"
$INNER set-option -p -t inner:4 'pane-colours[9]' colour201 || fail "set 4b failed"
$INNER respawn-pane -k -t inner:4 "printf '\\033[1;31mB'; exec sleep 100" ||
	fail "respawn-pane 4 failed"
$INNER select-window -t inner:4 || fail "select-window 4 failed"
check 1 '\033[1m\033[38;5;201mB' "bold with a palette" contains

wait
exit 0
