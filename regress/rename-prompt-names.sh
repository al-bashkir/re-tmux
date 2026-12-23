#!/bin/sh

# Fails on tmux 3.8 on purpose: it has no -n for the rename commands
# -n of rename-session, rename-window and select-pane -T takes the new name or
# title as it is (tmux 9759a56863). The default rename prompts use it, so Enter
# in a prompt keeps a name with a format, a quote or a hash.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -Ltest -f/dev/null"
OUTER="$TEST_TMUX -Ltest2 -f/dev/null"

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
}
trap cleanup 0 1 15

fail() { echo "$1" >&2; exit 1; }

# wait_for TEXT, wait_gone TEXT: wait until the screen of the client has TEXT,
# or does not have it.
wait_for()
{
	i=0
	while ! $OUTER capture-pane -p -t a | grep -qF -- "$1"; do
		i=$((i + 1))
		[ $i -lt 50 ] || return 1
		sleep 0.1
	done
}
wait_gone()
{
	i=0
	while $OUTER capture-pane -p -t a | grep -qF -- "$1"; do
		i=$((i + 1))
		[ $i -lt 50 ] || return 1
		sleep 0.1
	done
}

# is TARGET FORMAT WANT: the format has the value WANT for the target.
is()
{
	got=$($INNER display-message -p -t "$1" "$2")
	[ "$got" = "$3" ] || fail "$2 of $1: '$got', expected '$3'"
}

# accept PROMPT NAME: the prompt is open with NAME in it; Enter closes it.
accept()
{
	wait_for "($1) $2" || fail "$1: the prompt does not have '$2'"
	$OUTER send-keys -t a Enter
	wait_gone "($1)" || fail "$1: the prompt did not close"
	sleep 0.2
}

# click COLUMN: press the right button in the status line. No release: it could
# close the menu.
click() { $OUTER send-keys -t a -l "$(printf '\033[<2;%d;24M' "$1")"; }

stop_server $OUTER
stop_server $INNER
$INNER new-session -d -x 100 -y 24 -s one -n one cat || exit 1
$INNER new-window -d -n two cat || exit 1
$INNER set-option -g mouse on || exit 1
$INNER set-option -g status-left 'LEFT ' || exit 1
$INNER set-option -g window-status-format 'SECOND' || exit 1
$INNER set-option -g window-status-current-format 'FIRST' || exit 1

# Without -n the format is expanded, with -n it is not.
$INNER rename-session -t '$0' 'a#{session_id}' || exit 1
is '$0' '#{session_name}' 'a$0'
$INNER rename-window -t @0 'a#{window_id}' || exit 1
is @0 '#{window_name}' 'a@0'
$INNER select-pane -t %0 -T 'a#{pane_id}' || exit 1
is %0 '#{pane_title}' 'a%0'
S='s #{session_id} #S ## "x'
W='w #{window_id} #W ## "x'
T='t #{pane_id} #T ## "x'
W2='second #{window_id} #W "x'
$INNER rename-session -n -t '$0' -- "$S" || exit 1
is '$0' '#{session_name}' "$S"
$INNER rename-window -n -t @0 -- "$W" || exit 1
is @0 '#{window_name}' "$W"
$INNER rename-window -nt @1 -- "$W2" || exit 1
is @1 '#{window_name}' "$W2"
$INNER select-pane -n -t %0 -T "$T" || exit 1
is %0 '#{pane_title}' "$T"

$OUTER new-session -d -x 100 -y 24 -s a \
    "exec env TERM=xterm-256color $INNER -u attach-session" || exit 1
$OUTER set-option -g status off || exit 1
wait_for 'LEFT FIRST SECOND' || fail "the client did not attach"

# Enter in each default prompt keeps the name.
$OUTER send-keys -t a C-b '$'
accept rename-session "$S"
is '$0' '#{session_name}' "$S"
$OUTER send-keys -t a C-b ,
accept rename-window "$W"
is @0 '#{window_name}' "$W"
$OUTER send-keys -t a C-b T
accept select-pane "$T"
is %0 '#{pane_title}' "$T"

# The window menu, from the keyboard and with the mouse.
$OUTER send-keys -t a C-b '<'
wait_for 'New After' || fail "no window menu"
$OUTER send-keys -t a n
accept rename-window "$W"
is @0 '#{window_name}' "$W"
click 7
wait_for 'New After' || fail "no window menu with the mouse"
$OUTER send-keys -t a n
accept rename-window "$W"
is @0 '#{window_name}' "$W"
is @1 '#{window_name}' "$W2"

# The session menu.
click 2
wait_for 'New Session' || fail "no session menu"
$OUTER send-keys -t a r
accept rename-session "$S"
is '$0' '#{session_name}' "$S"

exit 0
