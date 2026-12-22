#!/bin/sh

# Fails on tmux 3.8 on purpose: the targets of switch-mode have the session ID
# The keys of switch-mode, one by one: each key moves the selection, and
# Enter shows which row it was on by running a command with its target. Also
# the keys that close the mode, editing the filter with Left and Right, the
# default Tab and BTab bindings, and names that look like formats.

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

wait_client_session()
{
	want=$1
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($INNER list-clients -F '#{client_session}' 2>/dev/null)
		[ "$got" = "$want" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "client session is '$got', expected '$want'"
}

# Windows by name: last charlie:0, main alpha:0, pick-one alpha:1, pick-two
# bravo:0, and one that is called like a format, bravo:1. The pane is four rows
# high: three rows of the list and the prompt.
$INNER new-session -d -s alpha -n main -x60 -y4 'exec sleep 100' || exit 1
$INNER new-window -d -t alpha: -n pick-one 'exec sleep 100' || exit 1
$INNER new-session -d -s bravo -n pick-two -x60 -y4 'exec sleep 100' ||
	exit 1
$INNER new-window -d -t bravo: -n xy 'exec sleep 100' || exit 1
$INNER rename-window -t bravo:1 'x##{pane_id}y' || exit 1
$INNER new-session -d -s charlie -n last -x60 -y4 'exec sleep 100' || exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -g window-size manual || exit 1
$INNER set-option -g escape-time 0 || exit 1
$INNER select-window -t alpha:main || exit 1

$OUTER new-session -d -s outer -x60 -y4 "$INNER attach -t alpha" || exit 1
$OUTER set-option -g status off || exit 1
$OUTER set-option -g window-size manual || exit 1
wait_client_session alpha

# open_window [filter]: switch-mode on the pane, with a command that records the
# target of the row that Enter is pressed on.
open_window()
{
	$INNER set-option -g @picked none || exit 1
	$INNER switch-mode -w -t alpha:main.0 -F 'W #{window_name}' \
		"set-option -g @picked '%%'" || exit 1
	wait_format alpha:main.0 '#{pane_mode}' switch-mode
}

# pick $expected [-l text] [key...]: open the mode, type the text, send the keys,
# then Enter.
pick()
{
	expected=$1
	shift
	open_window
	if [ "$1" = -l ]; then
		$INNER send-keys -t alpha:main.0 -l "$2" || exit 1
		shift 2
	fi
	[ $# -eq 0 ] || $INNER send-keys -t alpha:main.0 "$@" || exit 1
	$INNER send-keys -t alpha:main.0 Enter || exit 1
	wait_format alpha:main.0 '#{pane_in_mode}' 0
	got=$($INNER show-option -gv @picked)
	# The targets have the session IDs, in the order of the new-session.
	expected=$(printf '%s\n' "$expected" |
	    sed 's/=alpha:/$0:/; s/=bravo:/$1:/; s/=charlie:/$2:/')
	[ "$got" = "$expected" ] ||
		fail "keys '$*' picked '$got', expected '$expected'"
}

pick =charlie:0.
pick =alpha:0. Down
pick =bravo:1. Up
pick =alpha:1. Down Down
pick =alpha:1. C-n C-n
pick =alpha:1. C-j C-j
pick =alpha:0. Down Down C-p
pick =alpha:0. Down Down C-k
pick =charlie:0. Down Down Up Up
pick =charlie:0. Down Down Down Down Down
pick =bravo:0. NPage
pick =bravo:1. NPage NPage
pick =alpha:0. Up PPage
pick =charlie:0. Up PPage PPage

# Home and End are keys of the prompt: they move the cursor in the text and
# leave the selection where it is.
pick =charlie:0. End
pick =charlie:0. End Home
pick =alpha:0. Down End

# The filter: pick-one and pick-two are the only names with these letters.
pick =alpha:1. -l pick
pick =bravo:0. -l pick Down

# The text of the prompt follows Left, Right, Home and End.
open_window
$INNER send-keys -t alpha:main.0 -l ac || exit 1
$INNER send-keys -t alpha:main.0 Left || exit 1
$INNER send-keys -t alpha:main.0 -l b || exit 1
wait_capture '(search) abc'
$INNER send-keys -t alpha:main.0 Home || exit 1
$INNER send-keys -t alpha:main.0 -l X || exit 1
wait_capture '(search) Xabc'
$INNER send-keys -t alpha:main.0 End || exit 1
$INNER send-keys -t alpha:main.0 -l Y || exit 1
wait_capture '(search) XabcY'
$INNER send-keys -t alpha:main.0 Left Left Right Right Right Right || exit 1
$INNER send-keys -t alpha:main.0 Escape || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0

# Left and Right edit a filter that selects a row: "pk" with "ic" typed in the
# middle is "pick".
open_window
$INNER send-keys -t alpha:main.0 -l pk || exit 1
$INNER send-keys -t alpha:main.0 Left || exit 1
$INNER send-keys -t alpha:main.0 -l ic || exit 1
wait_capture '(search) pick'
$INNER send-keys -t alpha:main.0 Enter || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0
[ "$($INNER show-option -gv @picked)" = '$0:1.' ] ||
	fail "an edited filter picked $($INNER show-option -gv @picked)"

# A name that looks like a format is text, not expanded.
open_window
$INNER send-keys -t alpha:main.0 -l 'x#{' || exit 1
wait_capture 'W x#{pane_id}y'
$INNER send-keys -t alpha:main.0 Escape || exit 1
wait_format alpha:main.0 '#{pane_in_mode}' 0

# Escape, C-c, C-g and C-[ close the mode and do not run the command.
for key in Escape C-c C-g 'C-['; do
	open_window
	$INNER send-keys -t alpha:main.0 "$key" || exit 1
	wait_format alpha:main.0 '#{pane_in_mode}' 0
	[ "$($INNER show-option -gv @picked)" = none ] ||
		fail "$key ran the command"
done

exit 0
