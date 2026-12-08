#!/bin/sh

# display-menu: the starting choice (-C: a number, - for none; an error for
# text that is not a number), the title (it is expanded), the styles of -s, -S
# and -H, a menu that has only separators (nothing is shown), and the message
# of a menu with an item that has no command.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# shown: whether the outer screen shows a menu (the corner of its border).
shown() { $TMUX2 capture-pane -p | grep -q '┌'; }

# gone: wait (at most 5 s) until the menu is closed.
gone()
{
	n=0
	while shown; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the menu is not closed"
		sleep 0.1
	done
}

# open WHAT ARGS...: a menu with the arguments and two items is shown.
open()
{
	what=$1
	shift
	$TMUX display-menu -c "$C" "$@" 'First' f 'set -g @r first' 'Second' s 'set -g @r second' >/dev/null 2>&1 &
	n=0
	until shown; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$what: no menu"
		sleep 0.1
	done
}

# close: close the menu with a key.
close()
{
	$TMUX2 send-keys Escape
	gone "$1"
}

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

# The starting choice: errors, and the forms that open a menu.
want "-C text" "$($TMUX display-menu -c "$C" -C abc First f true 2>&1)" "starting choice invalid"
want "-C negative" "$($TMUX display-menu -c "$C" -C -5 First f true 2>&1)" "starting choice too small"
want "-C large" "$($TMUX display-menu -c "$C" -C 99999999999 First f true 2>&1)" "starting choice too large"
for choice in 0 1 5 -; do
	open "-C $choice" -C "$choice"
	close "-C $choice"
done

# The title is expanded and shown.
open "-T" -T '#{session_name}-title'
$TMUX2 capture-pane -p | grep -q 's-title' || fail "-T: no title on the screen"
close "-T"

# The styles are accepted.
open "styles" -s 'fg=red' -S 'fg=blue' -H 'bg=green'
close "styles"

# A key runs its command, and the menu closes.
$TMUX set -gu @r
open "key"
$TMUX2 send-keys s
gone "key"
n=0
until [ "$($TMUX show-options -gqv @r)" = second ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "key: @r is '$($TMUX show-options -gqv @r)'"
	sleep 0.1
done

# A menu that has only separators shows nothing and is not an error.
out=$($TMUX display-menu -c "$C" '' '' 2>&1) || fail "separators: $out"
want "separators" "$out" ""
shown && fail "separators: a menu is shown"

# An item with no key and no command is an error of the arguments.
want "arguments" "$($TMUX display-menu -c "$C" First f 2>&1)" "not enough arguments"

exit 0
