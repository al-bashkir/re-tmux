#!/bin/sh

# The list of the configuration files that the server reads (the format config_files): a path
# with "~/" has the home directory in place of the "~", a path with $NAME has the value of the
# variable (also an empty value, and with the bytes as they are), a path with a variable that is
# not set is left out, and a path that is there twice is there once. The files need not be there.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# files NAME HOME XDG: the server starts with this HOME and XDG_CONFIG_HOME (the variable is not
# set when XDG is "-unset"), and the list of the files is shown. The names of the files are
# those of tmux (/etc/tmux.conf and the directory tmux): the list is cut to what they give.
files()
{
	stop_server $TMUX
	if [ "$3" = -unset ]; then
		env -u XDG_CONFIG_HOME HOME="$2" $TMUX new-session -d -s t 'sleep 100' || fail "$1: new-session failed"
	else
		env XDG_CONFIG_HOME="$3" HOME="$2" $TMUX new-session -d -s t 'sleep 100' || fail "$1: new-session failed"
	fi
	$TMUX display-message -p '#{config_files}'
}

check()
{
	got=$(files "$1" "$2" "$3")
	[ "$got" = "$4" ] || fail "$1: got '$got', want '$4'"
}

H="$DIR/h"
X="$DIR/x"
mkdir "$H" "$X" || exit 1

check both "$H" "$X" "/etc/tmux.conf,$H/.tmux.conf,$X/tmux/tmux.conf,$H/.config/tmux/tmux.conf"
check unset "$H" -unset "/etc/tmux.conf,$H/.tmux.conf,$H/.config/tmux/tmux.conf"
# The same path twice is there once.
check twice "$H" "$H/.config" "/etc/tmux.conf,$H/.tmux.conf,$H/.config/tmux/tmux.conf"
# The value is used as it is: a "/" at its end gives two, and an empty value gives a path from "/".
check slash "$H" "$X/" "/etc/tmux.conf,$H/.tmux.conf,$X//tmux/tmux.conf,$H/.config/tmux/tmux.conf"
check empty "$H" "" "/etc/tmux.conf,$H/.tmux.conf,/tmux/tmux.conf,$H/.config/tmux/tmux.conf"
exit 0
