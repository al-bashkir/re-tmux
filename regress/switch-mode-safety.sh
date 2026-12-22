#!/bin/sh

# Fails on tmux 3.8 on purpose: the targets of switch-mode have the session ID
# switch-mode with input that a user or a program can make: a very long filter,
# bytes that are not UTF-8, names that look like formats and commands, sizes of
# one cell, rows that go away while the mode is open, and the mode that kills
# its own window or pane. The server must stay up with no panic file.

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
MARK="$DIR/marker"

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

wait_gone()
{
	i=0
	while [ "$i" -lt 50 ]; do
		$INNER list-panes -a -F '#{pane_id}' 2>/dev/null |
		    grep -q -x "$1" || return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "pane $1 is still there"
}

# Sessions and windows. The name of one window looks like a format; the title of
# one pane (set by the program in it) looks like a format and like a command.
$INNER new-session -d -s alpha -n main -x60 -y15 'exec sleep 100' || exit 1
$INNER split-window -d -h -t alpha:main 'exec sleep 100' || exit 1
$INNER new-window -d -t alpha: -n fmt 'exec sleep 100' || exit 1
$INNER rename-window -t alpha:fmt 'f##{session_name}x' || exit 1
$INNER new-window -d -t alpha: -n title \
	"printf '\\033]2;t#{session_name}u#(touch $MARK)v\\007'; exec sleep 100" ||
	exit 1
$INNER new-session -d -s bravo -n two -x60 -y15 'exec sleep 100' || exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -g window-size manual || exit 1
$INNER set-option -g escape-time 0 || exit 1
$INNER select-window -t alpha:main || exit 1

$OUTER new-session -d -s outer -x60 -y15 "$INNER attach -t alpha" || exit 1
$OUTER set-option -g status off || exit 1
$OUTER set-option -g window-size manual || exit 1
sleep 0.5

# Names and titles are text: a format in a name or title is not expanded and a
# command in a title is not run.
$INNER switch-mode -w -t alpha:main.0 -F 'W #{window_name} #{pane_title}' ||
	exit 1
wait_capture 'W f#{session_name}x'
wait_capture 'W title t'
captured=$(capture)
printf '%s\n' "$captured" | grep -q 'falphax' && fail "a name was expanded"
printf '%s\n' "$captured" | grep -q 'talphau' && fail "a title was expanded"
sleep 0.3
[ -e "$MARK" ] && fail "a command in a title ran"
# Filter by a part of them.
$INNER send-keys -t alpha:main.0 -l 'f#{' || exit 1
wait_capture 'W f#{session_name}x'
$INNER send-keys -t alpha:main.0 C-u || exit 1
$INNER send-keys -t alpha:main.0 -l 'touch' || exit 1
wait_capture 'W title'
sleep 0.3
[ -e "$MARK" ] && fail "a command in a title ran"
$INNER send-keys -t alpha:main.0 Escape || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0

# A filter of 8000 characters (it matches nothing), then the text is cleared
# and the rows are back. Also one that is all operators and spaces.
long=$(printf '%08000d' 0 | tr 0 a)
$INNER switch-mode -w -t alpha:main.0 -F 'W #{window_name}' || exit 1
wait_capture 'W main'
$INNER send-keys -t alpha:main.0 -l "$long" || exit 1
alive "long filter"
wait_format alpha:main.0 '#{pane_mode}' switch-mode
$INNER send-keys -t alpha:main.0 C-u || exit 1
wait_capture 'W main'
$INNER send-keys -t alpha:main.0 -l "'^\$!| ' | | !" || exit 1
alive "operators"
$INNER send-keys -t alpha:main.0 C-u || exit 1
wait_capture 'W main'

# Bytes that are not UTF-8, typed in the pane and sent from the terminal.
$INNER send-keys -t alpha:main.0 -H ff fe c3 28 80 || exit 1
alive "bytes in the pane"
$OUTER send-keys -t outer:0.0 -H ff fe c3 28 e2 82 80 f0 9f || exit 1
sleep 0.3
alive "bytes from the terminal"
wait_format alpha:main.0 '#{pane_mode}' switch-mode
$INNER send-keys -t alpha:main.0 Escape || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0

# One row, one column, two columns: the size of the window goes below what the
# list needs.
$INNER switch-mode -Zw -t alpha:main.0 -F 'W #{window_name}' || exit 1
wait_capture 'W main'
for size in 1x1 2x2 1x5 5x1 3x3 60x15; do
	$INNER resize-window -t alpha:main -x"${size%x*}" -y"${size#*x}" ||
		fail "resize-window $size"
	$INNER send-keys -t alpha:main.0 -l a || exit 1
	$INNER send-keys -t alpha:main.0 Down Up PPage NPage BSpace || exit 1
	alive "size $size"
done
$INNER send-keys -t alpha:main.0 Escape || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0
wait_format alpha:main '#{window_zoomed_flag}' 0

# Rows that go away while the list is open: Enter finds nothing and the mode
# stays; the other rows still work.
$INNER set-option -g @picked none || exit 1
$INNER new-window -d -t alpha: -n gone 'exec sleep 100' || exit 1
$INNER switch-mode -w -t alpha:main.0 -F 'W #{window_name}' \
	"set-option -g @picked '%%'" || exit 1
wait_capture 'W gone'
$INNER send-keys -t alpha:main.0 -l gone || exit 1
$INNER kill-window -t alpha:gone || exit 1
$INNER send-keys -t alpha:main.0 Enter || exit 1
sleep 0.3
alive "row gone"
wait_format alpha:main.0 '#{pane_mode}' switch-mode
[ "$($INNER show-option -gv @picked)" = none ] || fail "a gone row ran the command"
$INNER send-keys -t alpha:main.0 C-u || exit 1
$INNER send-keys -t alpha:main.0 -l two || exit 1
$INNER send-keys -t alpha:main.0 Enter || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0
[ "$($INNER show-option -gv @picked)" = '$1:0.' ] ||
	fail "picked $($INNER show-option -gv @picked)"

# A session that goes away: the session list.
$INNER new-session -d -s charlie -n x 'exec sleep 100' || exit 1
$INNER switch-mode -s -t alpha:main.0 -F 'S #{session_name}' \
	"set-option -g @picked '%%'" || exit 1
wait_capture 'S charlie'
$INNER send-keys -t alpha:main.0 -l charlie || exit 1
$INNER kill-session -t charlie || exit 1
$INNER send-keys -t alpha:main.0 Enter || exit 1
sleep 0.3
alive "session gone"
wait_format alpha:main.0 '#{pane_mode}' switch-mode
$INNER send-keys -t alpha:main.0 Escape || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0

# The mode on a pane that goes away, with and without -Z: kill-pane, kill-window
# and the command of the mode killing its own window or pane.
for opt in -w -Zw -s; do
	$INNER new-window -d -t alpha: -n doomed 'exec sleep 100' || exit 1
	$INNER split-window -d -t alpha:doomed 'exec sleep 100' || exit 1
	pane=$($INNER display-message -p -t alpha:doomed.0 '#{pane_id}')
	$INNER switch-mode $opt -t "$pane" || exit 1
	wait_format "$pane" '#{pane_mode}' switch-mode
	$INNER kill-pane -t "$pane" || exit 1
	wait_gone "$pane"
	alive "kill-pane $opt"
	$INNER kill-window -t alpha:doomed || exit 1

	$INNER new-window -d -t alpha: -n doomed 'exec sleep 100' || exit 1
	pane=$($INNER display-message -p -t alpha:doomed.0 '#{pane_id}')
	$INNER switch-mode $opt -t "$pane" || exit 1
	wait_format "$pane" '#{pane_mode}' switch-mode
	$INNER kill-window -t alpha:doomed || exit 1
	wait_gone "$pane"
	alive "kill-window $opt"
done

# The command kills the window of the row that is chosen, which is the window
# of the mode, and the pane that has the mode.
for opt in -w -Zw; do
	$INNER new-window -d -t alpha: -n doomed 'exec sleep 100' || exit 1
	$INNER split-window -d -t alpha:doomed 'exec sleep 100' || exit 1
	pane=$($INNER display-message -p -t alpha:doomed.0 '#{pane_id}')
	$INNER switch-mode $opt -t "$pane" -F 'W #{window_name}' \
		"kill-window -t '%%'" || exit 1
	wait_format "$pane" '#{pane_mode}' switch-mode
	$INNER send-keys -t "$pane" -l doomed || exit 1
	$INNER send-keys -t "$pane" Enter || exit 1
	wait_gone "$pane"
	alive "command kills its window $opt"

	$INNER new-window -d -t alpha: -n doomed 'exec sleep 100' || exit 1
	pane=$($INNER display-message -p -t alpha:doomed.0 '#{pane_id}')
	$INNER switch-mode $opt -t "$pane" -F 'W #{window_name}' \
		"run-shell -b '$INNER kill-pane -t #{pane_id}'" || exit 1
	wait_format "$pane" '#{pane_mode}' switch-mode
	$INNER send-keys -t "$pane" -l doomed || exit 1
	$INNER send-keys -t "$pane" Enter || exit 1
	wait_gone "$pane"
	alive "command kills its pane $opt"
done

# -k: the pane goes with the mode, also when another client kills the session
# of the rows.
$INNER new-window -d -t alpha: -n killme 'exec sleep 100' || exit 1
pane=$($INNER display-message -p -t alpha:killme.0 '#{pane_id}')
$INNER switch-mode -kw -t "$pane" || exit 1
wait_format "$pane" '#{pane_mode}' switch-mode
$INNER send-keys -t "$pane" C-g || exit 1
wait_gone "$pane"
alive "-k"

# A command with a target that has characters of the command syntax.
$INNER new-session -d -s 'a;b"c$d' -n x 'exec sleep 100' || exit 1
$INNER set-option -g @picked none || exit 1
$INNER switch-mode -s -t alpha:main.0 -F 'S #{session_name}' \
	"set-option -g @picked '%%'" || exit 1
wait_capture 'S a;b'
$INNER send-keys -t alpha:main.0 -l 'a;b' || exit 1
$INNER send-keys -t alpha:main.0 Enter || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0
[ "$($INNER show-option -gv @picked)" = '$3:' ] ||
	fail "picked $($INNER show-option -gv @picked)"

alive "end"
[ -z "$(ls server-panic-*.txt client-panic.txt 2>/dev/null)" ] ||
	fail "a panic"
exit 0
