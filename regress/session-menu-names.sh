#!/bin/sh

# Fails on tmux 3.8 on purpose: the session menu shows every session name as it is, also with quotes and formats
# The menu of a right click on the session name in the status line has the name
# in its title, in the "Switch To" items and in the rename prompt. Read them on
# the screen of the outer server that runs the client.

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

status=0

# wait_for TEXT: wait until the screen of the client has TEXT.
wait_for()
{
	i=0
	while ! $OUTER capture-pane -p -t a | grep -qF -- "$1"; do
		i=$((i + 1))
		[ $i -lt 50 ] || return 1
		sleep 0.1
	done
}

# wait_gone TEXT: wait until the screen of the client does not have TEXT.
wait_gone()
{
	i=0
	while $OUTER capture-pane -p -t a | grep -qF -- "$1"; do
		i=$((i + 1))
		[ $i -lt 50 ] || return 1
		sleep 0.1
	done
}

# check NAME OTHER: open the menu in the session NAME, with a second session
# OTHER. The names are set through an option, so that they are not expanded.
check()
{
	stop_server $OUTER
	stop_server $INNER
	$INNER new-session -d -x 100 -y 24 -s one cat || exit 1
	$INNER new-session -d -x 100 -y 24 -s two cat || exit 1
	$INNER set-option -g mouse on || exit 1
	$INNER set-option -g status-left 'STATUSLEFT' || exit 1
	$INNER set-option -g status-left-length 20 || exit 1
	$INNER set-option -g @one "$1" || exit 1
	$INNER set-option -g @two "$2" || exit 1
	$INNER rename-session -t two '#{@two}' || exit 1
	$INNER rename-session -t one '#{@one}' || exit 1
	[ "$($INNER display-message -p -t '$0' '#{session_name}')" = "$1" ] ||
		{ echo "the session did not get the name '$1'" >&2; exit 1; }

	$OUTER new-session -d -x 100 -y 24 -s a \
	    "exec env TERM=xterm-256color $INNER -u attach-session -t '\$0'" || exit 1
	$OUTER set-option -g status off || exit 1
	wait_for STATUSLEFT || { echo "the client did not attach" >&2; exit 1; }

	$OUTER send-keys -t a -l "$(printf '\033[<2;3;24M')"
	wait_for 'New Session' ||
		{ echo "$1: no menu" >&2; status=1; return; }
	wait_for "─$1─" ||
		{ echo "$1: not in the title" >&2; status=1; }
	wait_for "│ Switch To $2 " ||
		{ echo "$2: not in the Switch To item" >&2; status=1; }
	$OUTER send-keys -t a -l r
	wait_for "(rename-session) $1" ||
		{ echo "$1: not in the rename prompt" >&2; status=1; return; }

	# Enter keeps the name: it is not expanded again. A name with a ' is not
	# checked: the '%%' of the command changes it, also in tmux.
	case $1 in *\'*) return ;; esac
	$OUTER send-keys -t a Enter
	wait_gone '(rename-session)' ||
		{ echo "$1: the rename prompt did not close" >&2; status=1; }
	sleep 0.2
	got=$($INNER display-message -p -t '$0' '#{session_name}')
	[ "$got" = "$1" ] ||
		{ echo "$1: Enter in the prompt made it '$got'" >&2; status=1; }
}

check plain other
check "it's" "two' words"
check 'a#{pid}b' 'c#{pid}d'
check 'a,b}c' '{d};"e"'
check 'x$HOME;y' '~#S'

# The other three bindings have the same command.
want=$($INNER list-keys -T root MouseDown3StatusLeft | sed 's/.*run-shell/run-shell/')
[ -n "$want" ] || { echo "MouseDown3StatusLeft is not bound" >&2; exit 1; }
for key in M-MouseDown3StatusLeft MouseDown3SideStatusLeft M-MouseDown3SideStatusLeft; do
	got=$($INNER list-keys -T root $key | sed 's/.*run-shell/run-shell/')
	[ "$got" = "$want" ] || { echo "$key: got '$got'" >&2; status=1; }
done

exit $status
