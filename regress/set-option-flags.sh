#!/bin/sh

# set-option: -o (set only if not set), -q (no error), -a (append), -u and -U
# (unset; -U also in the panes of the window), an array item by its key, the
# errors (invalid option, ambiguous option, not an array, already set, empty
# value, missing argument, a value that is not right), -F, and the commands
# set-window-option and set-hook with the same flags.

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

# ok COMMAND...: the command works and says nothing.
ok()
{
	got=$($TMUX "$@" 2>&1) || fail "$*: failed ($got)"
	[ -z "$got" ] || fail "$*: said '$got'"
}

# is WANT COMMAND...: the command prints WANT.
is()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1) || fail "$*: failed ($got)"
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}

$TMUX new -d -x80 -y24 -s t 'sleep 100' || exit 1
$TMUX splitw -d -t t:0 'sleep 100' || fail "splitw"

# -o: only if it is not set; -q: no error.
ok set -g @a 1
err 'already set: @a' set -go @a 2
is 1 show -gv @a
ok set -goq @a 2
is 1 show -gv @a
ok set -go @b 2
is 2 show -gv @b
ok set -ga @b x
is 2x show -gv @b
err 'empty value' set -g @b
ok set -ga @c y
is y show -gv @c

# An array item by its key.
ok set -g status-format[0] a
err 'already set: status-format[0]' set -go status-format[0] b
ok set -goq status-format[0] b
ok set -go status-format[5] z
is z show -gv status-format[5]
ok set -ga status-format[0] c
is ac show -gv status-format[0]
err 'empty value' set -g status-format[0]
ok set -gu status-format[5]
is '' show -gv status-format[5]
ok set -gu status-format[0]
is '' show -gv status-format[0]
ok set -g status-format 'p,q'
is p show -gv status-format[0]
is q show -gv status-format[1]
err 'not an array: status[0]' set -g status[0] x
err 'not an array: @a[0]' set -g @a[0] x
ok set -g status-format[x] y
is y show -gv status-format[x]
err 'not an array: status[0]' set -gq status[0] x

# -u: unset (a user option goes, a global option has its default again).
ok set -gu @a
is '' show -gqv @a
ok set -u -t t @nosuch
ok set -g history-limit 77
is 77 show -gv history-limit
ok set -gu history-limit
is 2000 show -gv history-limit

# The errors of a name and of a value.
err 'invalid option: nosuch' set -g nosuch x
ok set -gq nosuch x
err 'ambiguous option: status-f' set -g status-f x
ok set -gq status-f x
err 'unknown value: bogus' set -g status-position bogus
err 'value is invalid: abc' set -g history-limit abc
err 'bad value: maybe' set -g mouse maybe
err 'missing argument' set-hook -g
ok set -g mouse on
ok set -g mouse
is off show -gv mouse
ok set -g status-position top
ok set -g status-position
is bottom show -gv status-position

# -F expands the value, and the value of a user option is its text.
ok set -g -F @f '#{session_name}'
is t show -gv @f
ok set -g @g '#{session_name}'
is '#{session_name}' show -gv @g

# The scope: a session option, a window option, a pane option, a server
# option, and set-window-option.
ok set -t t status-left L
is L show -v -t t status-left
ok set -w -t t:0 automatic-rename off
is off show -wv -t t:0 automatic-rename
ok setw -t t:0 automatic-rename on
is on show -wv -t t:0 automatic-rename
ok setw -gq nosuch 1
err 'invalid option: nosuch' setw -g nosuch 1
ok set -s escape-time 33
is 33 show -sv escape-time

# -U: also in the panes of the window.
p0=$($TMUX list-panes -t t:0 -F '#{pane_id}' | sed -n 1p)
p1=$($TMUX list-panes -t t:0 -F '#{pane_id}' | sed -n 2p)
ok set -w -t t:0 window-style fg=red
ok set -p -t "$p0" window-style bg=blue
ok set -p -t "$p1" window-style bg=green
is 'window-style fg=red' show -w -t t:0 window-style
is 'window-style bg=blue' show -p -t "$p0" window-style
ok set -U -t t:0 window-style
is '' show -w -t t:0 window-style
is '' show -p -t "$p0" window-style
is '' show -p -t "$p1" window-style

# set-hook with the same flags: a hook is an array of commands.
ok set-hook -g window-linked 'display-message a'
ok set-hook -ga window-linked 'display-message b'
is 'window-linked[0] display-message a
window-linked[1] display-message b' show-hooks -g window-linked
err 'command set-hook: unknown flag -o' set-hook -go window-linked[0] 'display-message c'
ok set-hook -gu window-linked[0]
is 'window-linked[1] display-message b' show-hooks -g window-linked
ok set-hook -gu window-linked
is 'window-linked' show-hooks -g window-linked
ok set-hook -g @h 'display-message d'
is 'display-message d' show -gv @h
err 'unknown command: nosuch' set-hook -g window-linked nosuch

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
