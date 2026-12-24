#!/bin/sh

# Fails on tmux 3.8 on purpose: the targets of switch-mode have the session ID
# A read-only client cannot use switch-mode: its keys and mouse events do not
# reach the mode (no filter, no selection, no Enter, no Escape), the command of
# the mode that changes things does not run for it, and the Tab binding that
# opens the mode is refused. A client that can write uses the same mode.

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

alive()
{
	$INNER display-message -p alive >/dev/null 2>&1 ||
		fail "the server stopped: $1"
}

capture()
{
	$OUTER capture-pane -p -t "$1" 2>/dev/null
}

wait_capture()
{
	target=$1
	marker=$2
	i=0
	while [ "$i" -lt 50 ]; do
		captured=$(capture "$target")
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

$INNER new-session -d -s alpha -n main -x60 -y15 'exec sleep 100' || exit 1
$INNER split-window -d -h -t alpha:main 'exec sleep 100' || exit 1
$INNER new-window -d -t alpha: -n pick-one 'exec sleep 100' || exit 1
$INNER new-window -d -t alpha: -n pick-two 'exec sleep 100' || exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -g window-size manual || exit 1
$INNER set-option -g escape-time 0 || exit 1
$INNER set-option -g mouse on || exit 1
$INNER select-window -t alpha:main || exit 1

# One client that can write (rw) and one that cannot (ro).
$OUTER new-session -d -s rw -x60 -y15 "$INNER attach -t alpha" || exit 1
$OUTER new-session -d -s ro -x60 -y15 "$INNER attach -r -t alpha" || exit 1
$OUTER set-option -g status off || exit 1
$OUTER set-option -g window-size manual || exit 1
sleep 0.7
rw=
ro=
for line in $($INNER list-clients -F '#{client_name},#{client_readonly}'); do
	case "$line" in
	*,0) rw=${line%,*} ;;
	*,1) ro=${line%,*} ;;
	esac
done
[ -n "$rw" ] && [ -n "$ro" ] || fail "clients: rw '$rw' ro '$ro'"

keys_ro()
{
	$OUTER send-keys -t ro:0.0 "$@" || exit 1
	sleep 0.3
}

# The mode runs a command that changes the server. The keys of the read-only
# client do nothing: the list is as it was, the mode stays, the command does not
# run.
$INNER set-option -g @picked none || exit 1
$INNER switch-mode -w -t alpha:main.0 -F 'W #{window_name}' \
	"set-option -g @picked '%%'" || exit 1
wait_capture ro:0.0 'W pick-two'
keys_ro -l zzz
keys_ro Down Down Up End Home PPage NPage
keys_ro Escape
keys_ro C-c
keys_ro Enter
wait_capture ro:0.0 'W pick-two'
wait_format alpha:main.0 '#{pane_mode}' switch-mode
[ "$($INNER show-option -gv @picked)" = none ] ||
	fail "the read-only client ran the command"
alive "keys of the read-only client"

# Mouse: a click and a double click on a row, the wheel.
keys_ro -l "$(printf '\033[<0;5;3M\033[<0;5;3m\033[<0;5;3M\033[<0;5;3m')"
keys_ro -l "$(printf '\033[<65;5;3M\033[<64;5;3M')"
[ "$($INNER show-option -gv @picked)" = none ] ||
	fail "a double click of the read-only client ran the command"
wait_format alpha:main.0 '#{pane_mode}' switch-mode

# The same keys from the client that can write do work.
$INNER send-keys -c "$rw" -t alpha:main.0 Down Enter || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0
[ "$($INNER show-option -gv @picked)" = '$0:1.' ] ||
	fail "the other client picked '$($INNER show-option -gv @picked)'"

# A command that kills: the read-only client cannot reach Enter.
$INNER switch-mode -w -t alpha:main.0 -F 'W #{window_name}' \
	"kill-window -t '%%'" || exit 1
wait_capture ro:0.0 'W pick-two'
keys_ro -l pick-two
keys_ro Enter
wait_format alpha:main.0 '#{pane_mode}' switch-mode
[ "$($INNER list-windows -t alpha | wc -l)" = 3 ] ||
	fail "the read-only client killed a window"
$INNER send-keys -c "$rw" -t alpha:main.0 Escape || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0

# The Tab binding is a command that makes a pane: refused for the read-only
# client, and the window keeps its panes.
keys_ro C-b Tab
sleep 0.3
wait_format alpha:main '#{window_panes}' 2
wait_format alpha:main.0 '#{pane_in_mode}' 0
alive "binding"

[ -z "$(ls server-panic-*.txt client-panic.txt 2>/dev/null)" ] ||
	fail "a panic"
exit 0
