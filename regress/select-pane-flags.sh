#!/bin/sh
# Fails on tmux 3.8 on purpose: select-pane -m makes a floating pane active there.

# select-pane flags: -d and -e turn the input of a pane off and on, -m and -M
# set and clear the marked pane (-m on the marked pane clears it), -P and -g
# set and show the style of a pane, -T sets the title (a format), -l goes to
# the last pane, -Z keeps a zoomed window zoomed, and without -Z a select
# unzooms it. The directions -L -R -U -D move to the pane in that direction. A
# bad target or flag gives the error of the command.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# fmt TARGET FORMAT: the value of a format for a pane.
fmt() { $TMUX display-message -p -t "$1" "$2" || fail "display-message '$1' failed"; }

# active: the index of the active pane.
active() { fmt t:0 '#{pane_index}'; }

# err ARGS...: the error text of a command that must fail, and its status.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# Pane 0 on the left, pane 1 on the right top, pane 2 on the right bottom.
$TMUX new-session -d -x 80 -y 24 -s t sleep 100 || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"
$TMUX split-window -d -h -t t:0.0 sleep 100 || fail "split-window failed"
$TMUX split-window -d -v -t t:0.1 sleep 100 || fail "split-window failed"
want panes "$($TMUX list-panes -t t:0 -F '#{pane_index}:#{pane_active}:#{pane_left},#{pane_top}' | tr '\n' ' ')" \
	'0:1:0,0 1:0:41,0 2:0:41,13 '

# -d turns the input off, -e on (the pane is the target, not selected).
$TMUX select-pane -d -t t:0.1 || fail "select-pane -d failed"
want "-d" "$(fmt t:0.1 '#{pane_input_off}')" 1
want "-d other pane" "$(fmt t:0.2 '#{pane_input_off}')" 0
want "-d active" "$(active)" 0
$TMUX select-pane -e -t t:0.1 || fail "select-pane -e failed"
want "-e" "$(fmt t:0.1 '#{pane_input_off}')" 0
$TMUX select-pane -d -e -t t:0.1 || fail "select-pane -d -e failed"
want "-d -e" "$(fmt t:0.1 '#{pane_input_off}')" 0
$TMUX select-pane -e -d -t t:0.1 || fail "select-pane -e -d failed"
want "-e -d" "$(fmt t:0.1 '#{pane_input_off}')" 0

# -m marks a pane, a second -m on it clears the mark, -M clears it.
$TMUX select-pane -m -t t:0.1 || fail "select-pane -m failed"
want "-m" "$($TMUX list-panes -t t:0 -F '#{pane_index}:#{pane_marked}:#{pane_marked_set}' | tr '\n' ' ')" \
	'0:0:1 1:1:1 2:0:1 '
$TMUX select-pane -m -t t:0.2 || fail "select-pane -m 2 failed"
want "-m moves" "$($TMUX list-panes -t t:0 -F '#{pane_index}:#{pane_marked}' | tr '\n' ' ')" \
	'0:0 1:0 2:1 '
$TMUX select-pane -m -t t:0.2 || fail "select-pane -m again failed"
want "-m again" "$($TMUX list-panes -t t:0 -F '#{pane_index}:#{pane_marked}:#{pane_marked_set}' | tr '\n' ' ')" \
	'0:0:0 1:0:0 2:0:0 '
$TMUX select-pane -m -t t:0.1 || fail "select-pane -m failed"
$TMUX select-pane -M || fail "select-pane -M failed"
want "-M" "$($TMUX list-panes -t t:0 -F '#{pane_marked_set}' | tr '\n' ' ')" '0 0 0 '
$TMUX select-pane -M || fail "select-pane -M with no mark failed"

# -P sets the style of the pane, -g shows it (there is no check of the text).
$TMUX select-pane -P 'bg=red' -t t:0.1 || fail "select-pane -P failed"
want "-P" "$($TMUX show-options -p -t t:0.1 window-style)" 'window-style bg=red'
want "-P active" "$($TMUX show-options -p -t t:0.1 window-active-style)" 'window-active-style bg=red'
want "-g" "$($TMUX select-pane -g -t t:0.1)" 'bg=red'
want "-g other pane" "$($TMUX select-pane -g -t t:0.2)" 'default'
$TMUX select-pane -P 'fg=blue,bg=green' -t t:0.1 || fail "select-pane -P 2 failed"
want "-P again" "$($TMUX select-pane -g -t t:0.1)" 'fg=blue,bg=green'
$TMUX select-pane -P default -t t:0.1 || fail "select-pane -P default failed"
want "-P default" "$($TMUX select-pane -g -t t:0.1)" 'default'

# -T sets the title, and the title is expanded.
$TMUX select-pane -T foo -t t:0.2 || fail "select-pane -T failed"
want "-T" "$(fmt t:0.2 '#{pane_title}')" foo
$TMUX select-pane -T '#{pane_index}-x' -t t:0.2 || fail "select-pane -T format failed"
want "-T format" "$(fmt t:0.2 '#{pane_title}')" 2-x
$TMUX select-pane -T '' -t t:0.2 || fail "select-pane -T empty failed"
want "-T empty" "$(fmt t:0.2 '#{pane_title}')" ''

# The directions and -l.
$TMUX select-pane -t t:0.1 || fail "select-pane failed"
want "select" "$(active)" 1
$TMUX select-pane -L || fail "select-pane -L failed"
want "-L" "$(active)" 0
$TMUX select-pane -R || fail "select-pane -R failed"
want "-R" "$(active)" 1
$TMUX select-pane -D || fail "select-pane -D failed"
want "-D" "$(active)" 2
$TMUX select-pane -U || fail "select-pane -U failed"
want "-U" "$(active)" 1
$TMUX select-pane -l || fail "select-pane -l failed"
want "-l" "$(active)" 2
$TMUX select-pane -l || fail "select-pane -l again failed"
want "-l again" "$(active)" 1

# A zoomed window: a select unzooms it, with -Z it stays zoomed.
$TMUX resize-pane -Z -t t:0.1 || fail "resize-pane -Z failed"
want "zoomed" "$(fmt t:0 '#{window_zoomed_flag}')" 1
$TMUX select-pane -Z -t t:0.0 || fail "select-pane -Z failed"
want "-Z" "$(fmt t:0 '#{window_zoomed_flag}:#{pane_index}')" 1:0
$TMUX select-pane -Z -R || fail "select-pane -Z -R failed"
want "-Z -R" "$(fmt t:0 '#{window_zoomed_flag}:#{pane_index}')" 1:1
$TMUX select-pane -Z -l || fail "select-pane -Z -l failed"
want "-Z -l" "$(fmt t:0 '#{window_zoomed_flag}:#{pane_index}')" 1:0
$TMUX select-pane -t t:0.2 || fail "select-pane unzoom failed"
want "no -Z" "$(fmt t:0 '#{window_zoomed_flag}:#{pane_index}')" 0:2
$TMUX select-pane -Z -t t:0.1 || fail "select-pane -Z unzoomed failed"
want "-Z unzoomed" "$(fmt t:0 '#{window_zoomed_flag}:#{pane_index}')" 0:1

# last-pane: the same, with its own flags.
$TMUX last-pane || fail "last-pane failed"
want "last-pane" "$(active)" 2
$TMUX last-pane -d || fail "last-pane -d failed"
want "last-pane -d" "$(fmt t:0.1 '#{pane_input_off}')" 1
want "last-pane -d active" "$(active)" 2
$TMUX last-pane -e || fail "last-pane -e failed"
want "last-pane -e" "$(fmt t:0.1 '#{pane_input_off}')" 0
want "last-pane -e active" "$(active)" 2
$TMUX new-window -d -t t:1 sleep 100 || fail "new-window failed"

# Errors.
want "bad pane" "$(err select-pane -t t:0.9)" "can't find pane: 9"
want "bad flag" "$(err select-pane -a)" "command select-pane: unknown flag -a"
want "argument" "$(err select-pane extra)" "command select-pane: too many arguments (need at most 0)"
want "no -T value" "$(err select-pane -T)" "command select-pane: -T expects an argument"
want "no last pane" "$(err last-pane -t t:1)" "no last pane"
want "last-pane window" "$(err last-pane -t t:9)" "can't find window: 9"

# -m of a floating pane marks it and does not make it active.
$TMUX new-window -d -t t:2 sleep 100 || fail "new-window failed"
$TMUX new-pane -d -t t:2 sleep 100 || fail "new-pane failed"
$TMUX select-pane -m -t t:2.1 || fail "select-pane -m of a floating pane failed"
want "-m floating" "$(fmt t:2.1 '#{pane_marked}:#{pane_active}')" 1:0

exit 0
