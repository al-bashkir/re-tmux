#!/bin/sh

# Fails on tmux 3.8 on purpose: the targets of switch-mode have the session ID
# The mouse in switch-mode: a click selects the row under it (also when the
# list is scrolled, and not a line past the last row), a double click runs the
# command and ends the mode, the wheel moves the selection by one row and stops
# at the ends, and a click on the prompt line moves the cursor of the prompt.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR=$DIR
export TMUX_TMPDIR
INNER="$TEST_TMUX -LtestI$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestO$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	$OUTER kill-server 2>/dev/null
	$INNER kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

capture()
{
	$OUTER capture-pane -p -t outer:0.0 2>/dev/null
}

wait_capture()
{
	marker=$1
	i=0
	while [ "$i" -lt 50 ]; do
		captured=$(capture)
		printf '%s\n' "$captured" | grep -Fq "$marker" && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "timed out waiting for '$marker'"
}

wait_format()
{
	target=$1
	format=$2
	want=$3
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($INNER display-message -p -t "$target" "$format" \
		    2>/dev/null)
		[ "$got" = "$want" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "$target format $format is '$got', expected '$want'"
}

# Five windows a to e in one session. The pane has five rows: four rows of the
# list and the prompt.
$INNER new-session -d -s alpha -n a -x60 -y5 'exec sleep 100' || exit 1
for n in b c d e; do
	$INNER new-window -d -t alpha: -n $n 'exec sleep 100' || exit 1
done
$INNER set-option -g status off || exit 1
$INNER set-option -g window-size manual || exit 1
$INNER set-option -g escape-time 0 || exit 1
$INNER set-option -g mouse on || exit 1
$INNER select-window -t alpha:a || exit 1

$OUTER new-session -d -s outer -x60 -y5 "$INNER attach -t alpha" || exit 1
$OUTER set-option -g status off || exit 1
$OUTER set-option -g window-size manual || exit 1
i=0
while [ "$i" -lt 50 ]; do
	[ "$($INNER list-clients -F '#{client_session}' 2>/dev/null)" = alpha ] &&
		break
	sleep 0.1
	i=$((i + 1))
done
[ "$i" -lt 50 ] || fail "the client did not attach"
sleep 0.5

# The mouse events of a terminal (SGR): a press and a release of the first
# button at the column $1 and the line $2 (from 1), the wheel down and up.
click() { printf '\033[<0;%s;%sM\033[<0;%s;%sm' "$1" "$2" "$1" "$2"; }
double() { click "$1" "$2"; click "$1" "$2"; }
down() { printf '\033[<65;5;3M'; }
up() { printf '\033[<64;5;3M'; }

open()
{
	$INNER set-option -g @picked none || exit 1
	$INNER switch-mode -w -t alpha:a.0 -F 'W #{window_name}' \
		"set-option -g @picked '%%'" || exit 1
	wait_format alpha:a.0 '#{pane_mode}' switch-mode
	wait_capture 'W d'
}

# pick $expected [-l text] input...: open the mode, type the text, send the
# input of the mouse, then Enter.
pick()
{
	expected=$1
	shift
	open
	if [ "$1" = -l ]; then
		$INNER send-keys -t alpha:a.0 -l "$2" || exit 1
		shift 2
		sleep 0.3
	fi
	$OUTER send-keys -t outer:0.0 -l "$(printf '%s' "$*")" || exit 1
	sleep 0.3
	$INNER send-keys -t alpha:a.0 Enter || exit 1
	wait_format alpha:a.0 '#{pane_in_mode}' 0
	got=$($INNER show-option -gv @picked)
	# The targets have the session ID: alpha is $0.
	expected=$(printf '%s\n' "$expected" | sed 's/=alpha:/$0:/')
	[ "$got" = "$expected" ] ||
		fail "input '$*' picked '$got', expected '$expected'"
}

pick =alpha:0.
pick =alpha:2. "$(click 5 3)"
pick =alpha:0. "$(click 5 1)"
pick =alpha:3. "$(click 5 4)"
# The wheel.
pick =alpha:2. "$(down)$(down)"
pick =alpha:0. "$(up)"
pick =alpha:4. "$(down)$(down)$(down)$(down)$(down)$(down)"
pick =alpha:3. "$(down)$(down)$(down)$(down)$(down)$(up)"
# The list is scrolled by one row: the first line of the screen is the second
# row of the list.
pick =alpha:1. "$(down)$(down)$(down)$(down)$(down)$(click 5 1)"
pick =alpha:4. "$(down)$(down)$(down)$(down)$(down)$(click 5 4)"
# A line below the last row: nothing is selected. Only the row d is in the list.
pick =alpha:3. -l d "$(click 5 3)"
pick =alpha:3. -l d "$(click 5 2)"

# A double click runs the command and ends the mode.
open
$OUTER send-keys -t outer:0.0 -l "$(double 5 2)" || exit 1
wait_format alpha:a.0 '#{pane_in_mode}' 0
[ "$($INNER show-option -gv @picked)" = '$0:1.' ] ||
	fail "double click picked '$($INNER show-option -gv @picked)'"

# A double click below the last row does not run it.
open
$INNER send-keys -t alpha:a.0 -l d || exit 1
sleep 0.3
$OUTER send-keys -t outer:0.0 -l "$(double 5 3)" || exit 1
sleep 0.5
wait_format alpha:a.0 '#{pane_mode}' switch-mode
[ "$($INNER show-option -gv @picked)" = none ] ||
	fail "a double click below the rows picked '$($INNER show-option -gv @picked)'"
$INNER send-keys -t alpha:a.0 Escape || exit 1
wait_format alpha:a.0 '#{pane_in_mode}' 0

# A click on the prompt line puts the cursor of the prompt in the text.
open
$INNER send-keys -t alpha:a.0 -l xyz || exit 1
wait_capture '(search) xyz'
$OUTER send-keys -t outer:0.0 -l "$(click 11 5)" || exit 1
sleep 0.3
$INNER send-keys -t alpha:a.0 -l Q || exit 1
wait_capture '(search) xQyz'
$OUTER send-keys -t outer:0.0 -l "$(click 4 5)" || exit 1
sleep 0.3
$INNER send-keys -t alpha:a.0 -l R || exit 1
wait_capture '(search) Rx'
$INNER send-keys -t alpha:a.0 Escape || exit 1
wait_format alpha:a.0 '#{pane_in_mode}' 0

[ -z "$(ls server-panic-*.txt client-panic.txt 2>/dev/null)" ] ||
	fail "a panic"
exit 0
