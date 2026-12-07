#!/bin/sh

# set-option reads the value of an option by its type, and gives the text of
# the error that the type says: a number (invalid, too small, too large), a key,
# a colour, a flag (a missing value toggles it), a choice (a missing value goes
# to the next choice), a command and a missing value. An array item can be set
# by its key, and an item is added to the end.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

# err WANT ARGS...: the command gives this error text.
err()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1)
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}

# value WANT OPTION: the value of the global option.
value()
{
	got=$($TMUX show -gv "$2" 2>&1)
	[ "$got" = "$1" ] || fail "$2: got '$got', want '$1'"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

# A number.
err 'value is invalid: abc' set -g history-limit abc
err 'value is invalid: 12x' set -g history-limit 12x
err 'value is too small: -1' set -g history-limit -1
err 'value is too large: 99999999999' set -g history-limit 99999999999
err 'empty value' set -g history-limit
$TMUX set -g history-limit 1234 || fail "history-limit"
value 1234 history-limit

# A key, a colour and a style.
err 'bad key: nonsense' set -g prefix nonsense
err 'empty value' set -g prefix
err 'bad colour: nonsense' set -g status-fg nonsense
err 'invalid colour: nonsense' set -g display-panes-colour nonsense
err 'invalid style: nonsense' set -g pane-border-style nonsense
$TMUX set -g prefix C-a || fail "prefix"
value C-a prefix
$TMUX set -g status-fg red || fail "status-fg"
value red status-fg

# A flag: no value toggles it.
$TMUX set -g mouse off || fail "mouse off"
err 'bad value: maybe' set -g mouse maybe
value off mouse
$TMUX set -g mouse || fail "mouse toggle"
value on mouse
$TMUX set -g mouse || fail "mouse toggle again"
value off mouse
$TMUX set -g mouse YES || fail "mouse YES"
value on mouse
$TMUX set -g mouse 0 || fail "mouse 0"
value off mouse

# A choice: no value goes to the next one, a number choice is by its text.
err 'unknown value: nonsense' set -g status-position nonsense
err 'unknown value: 1' set -g status 1
err 'unknown value: 7' set -g status 7
$TMUX set -g status-position || fail "status-position toggle"
value top status-position
$TMUX set -g status || fail "status toggle"
value off status
$TMUX set -g status || fail "status toggle again"
value on status
$TMUX set -g status 2 || fail "status 2"
value 2 status

# A string with a check, and a missing value.
err 'not a suitable shell: sh' set -g default-shell sh
err 'empty value' set -g set-titles-string
err 'empty value' set -g @u

# A command.
err 'unknown command: bogusbogus' set-hook -g window-linked bogusbogus
err 'unknown command: bogusbogus' set -g default-client-command bogusbogus
err 'empty value' set-hook -g window-linked

# An array: an item by its key, an item added with -a, and the whole array.
err 'bad colour: nonsense' set -g pane-colours[0] nonsense
$TMUX set -g pane-colours[0] red || fail "pane-colours[0]"
value red 'pane-colours[0]'
$TMUX set -g pane-colours 'red blue' || fail "pane-colours"
value 'red
blue' pane-colours
$TMUX set -g status-format[0] 'a b' || fail "status-format[0]"
$TMUX set -ga status-format[0] ' c' || fail "status-format[0] -a"
value 'a b c' 'status-format[0]'
err 'not an array: mouse[0]' set -g mouse[0] on
err 'not an array: @a[0]' set -g @a[0] on

$TMUX kill-server 2>/dev/null
rm -rf "$OUT"
exit 0
