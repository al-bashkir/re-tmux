#!/bin/sh

# show-options, show-window-options and show-hooks: -q, -A (an inherited
# value has a star), -v, -F, an array item by its key, -H, -B, the scope flags
# (-g, -s, -w, -p), a user option, and the errors (invalid option, ambiguous
# option, no such session, window or pane).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# err WANT COMMAND...: the command fails and says WANT.
err()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1) && fail "$*: no error ($got)"
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}

# is WANT COMMAND...: the command prints WANT.
is()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1) || fail "$*: failed ($got)"
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}

# has LINE COMMAND...: the command prints this line.
has()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1) || fail "$*: failed ($got)"
	printf '%s\n' "$got" | grep -qxF -- "$want" || fail "$*: no line '$want' in '$got'"
}

# hasnt LINE COMMAND...: the command does not print this line.
hasnt()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1) || fail "$*: failed ($got)"
	printf '%s\n' "$got" | grep -qxF -- "$want" && fail "$*: line '$want' in '$got'"
}

$TMUX new -d -x80 -y24 -s t 'sleep 100' || exit 1
$TMUX splitw -d -t t:0 'sleep 100' || fail "splitw"
p0=$($TMUX list-panes -t t:0 -F '#{pane_id}' | sed -n 1p)

# A value, -v, -F, a user option and the quotes of a string.
$TMUX set -g @words 'two words' || fail "set @words"
is '@words "two words"' show -g @words
is 'two words' show -gv @words
is 'display-time=750' show -g -F '#{option_name}=#{option_value}' display-time
is 'display-time 750' show -g display-time
$TMUX set -g status-left 'a"b' || fail "set status-left"
is "status-left 'a\"b'" show -g status-left

# -q: no error for a name that is not an option and for a scope that is
# missing.
err 'invalid option: nosuch' show nosuch
$TMUX show -q nosuch || fail "show -q nosuch"
err 'invalid option: @nosuch' show -g @nosuch
[ -z "$($TMUX show -gq @nosuch 2>&1)" ] || fail "show -gq @nosuch"
err 'ambiguous option: status-f' show -g status-f
[ -z "$($TMUX show -gq status-f 2>&1)" ] || fail "show -gq status-f"
err 'no such session: nosuch' show -t nosuch status-left
[ -z "$($TMUX show -q -t nosuch status-left 2>&1)" ] || fail "show -q -t nosuch"
err 'no such session: nosuch' show -t nosuch
[ -z "$($TMUX show -q -t nosuch 2>&1)" ] || fail "show -q -t nosuch (all)"
err 'no such window: nosuch' show -w -t nosuch
err 'no such pane: nosuch' show -p -t nosuch
err 'no such window: nosuch' showw -t nosuch automatic-rename

# -A: an inherited value has a star. The option of the session is not set, so
# it is the value of the global session options.
$TMUX set -g status-left GLOBAL || fail "set status-left"
$TMUX set -u -t t status-left || fail "unset status-left"
is '' show -t t status-left
is 'status-left* GLOBAL' show -A -t t status-left
has 'status-left* GLOBAL' show -A -t t
hasnt 'status-left GLOBAL' show -t t
has 'status-left GLOBAL' show -g
$TMUX set -t t status-left LOCAL || fail "set -t status-left"
is 'status-left LOCAL' show -A -t t status-left

# An array: the items with their keys, one item by its key, -v, and an array
# that has no item.
$TMUX set -g status-format[3] 'x y' || fail "set status-format[3]"
is 'status-format[3] "x y"' show -g status-format[3]
is 'x y' show -gv status-format[3]
is 'status-format[3]=x y' show -g -F '#{option_name}[#{option_array_key}]=#{option_value}' status-format[3]
has 'status-format[3] "x y"' show -g status-format
$TMUX set -g command-alias '' 2>/dev/null
$TMUX set -sg exit-empty on 2>/dev/null
$TMUX set -g status-format '' || fail "clear status-format"
is 'status-format' show -g status-format
is '' show -gv status-format

# The scopes.
$TMUX set -s escape-time 33 || fail "set -s"
is 'escape-time 33' show -s escape-time
has 'escape-time 33' show -s
hasnt 'escape-time 33' show -g
$TMUX set -w -t t:0 automatic-rename off || fail "set -w"
is 'automatic-rename off' show -w -t t:0 automatic-rename
is 'automatic-rename off' showw -t t:0 automatic-rename
has 'automatic-rename off' showw -t t:0
is 'off' showw -v -t t:0 automatic-rename
$TMUX set -p -t "$p0" window-style fg=red || fail "set -p"
is 'window-style fg=red' show -p -t "$p0" window-style
has 'window-style fg=red' show -p -t "$p0"
is 'window-style fg=red' show -p -t "$p0" -A window-style
$TMUX set -g mode-keys vi || fail "set mode-keys"
is 'mode-keys vi' showw -g mode-keys
hasnt 'mode-keys vi' show -g

# -H: the hooks are with the options (with a hook, they are at the end).
$TMUX set-hook -g after-new-window 'display-message a' || fail "set-hook"
hasnt 'after-new-window[0] display-message a' show -g
has 'after-new-window[0] display-message a' show -gH
is 'after-new-window[0] display-message a' show -g after-new-window

# show-hooks: only the hooks, one hook, -B (the subscriptions), -F.
has 'after-new-window[0] display-message a' show-hooks -g
hasnt 'status-left GLOBAL' show-hooks -g
is 'after-new-window[0] display-message a' show-hooks -g after-new-window
is 'client-attached' show-hooks -g client-attached
$TMUX set-hook -g -B '@mon:%*:#{pane_width}' || fail "set-hook -B"
is '@mon:%*:#{pane_width}' show-hooks -g -B @mon
has '@mon:%*:#{pane_width}' show-hooks -g -B
is '' show-hooks -g -B after-new-window
is '@mon=0' show-hooks -g -F '#{option_name}=#{hook_fire_count}' @mon
$TMUX set-hook -gu @mon || fail "set-hook -gu -B"
err 'invalid option: @mon' show-hooks -g -B @mon

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
