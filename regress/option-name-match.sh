#!/bin/sh
# Fails on tmux 3.8 on purpose: it has no mouse-pointer option, so "mou" is mouse there.

# set-option and show-options accept the start of an option name if it is
# only the start of one name, and an exact name that is also the start of
# another. A start of more than one name is "ambiguous option", an unknown name
# is "invalid option" (-q hides both). A user option has a name with @, and the
# key of an array item goes in brackets.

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

# out WANT ARGS...: the command prints this (stdout and stderr together).
out()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1)
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

out 'ambiguous option: hist' set -g hist 5
out 'ambiguous option: hist' show -g hist
out 'ambiguous option: pane-border-st' show -gv pane-border-st
out 'ambiguous option: window-st' show -gv window-st
out '' set -qg hist 5
out '' show -qg hist
out '' set -g history-l 5
out 5 show -gv history-limit
out 5 show -gv history-l
out 5 show -gv history-limit
# An exact name wins over the start of another name.
out on show -gv status
out 'invalid option: invalidopt' set -g invalidopt 1
out 'invalid option: histories' set -g histories 1
out '' set -gq invalidopt 1
out 'invalid option: @nosuch' show -gv @nosuch
out '' show -gqv @nosuch

out '' set -g mouse on
out 'ambiguous option: mou' show -g mou
out on show -gv mouse
out off show -gv mouse-p

# A user option, with the key that an option which is not an array can take
# on reading but not on writing.
out '' set -g @a 1
out 1 show -gv @a
out 1 show -gv '@a[0]'
out '@a[1] 1' show -g '@a[1]'
out 'not an array: @a[1]' set -g '@a[1]' 1

# The key of an array item.
out '' set -g 'status-form[3]' x
out x show -gv 'status-form[3]'
out x show -gv 'status-format[3]'
out 'invalid option: status-format]' set -g 'status-format]' 1

$TMUX kill-server 2>/dev/null
rm -rf "$OUT"
exit 0
