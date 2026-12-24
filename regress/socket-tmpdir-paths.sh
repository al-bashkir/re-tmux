#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 skips a bad TMUX_TMPDIR and takes /tmp.
#
# TMUX_TMPDIR must be an absolute path to something that exists, with no "..": else the client
# gives an error and takes no other directory. An empty one is skipped.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL
unset TMUX

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap 'rm -rf "$DIR"' 0 1 15
uid=$(id -u)
cd "$DIR" || exit 1
mkdir sub || exit 1

fail()
{
	echo "$*" >&2
	exit 1
}

# check TMUX_TMPDIR TEXT: list-sessions fails with the text (with the name of the directory of the
# socket as in tmux). No server starts, and the label has a name of its own.
check()
{
	err=$(TMUX_TMPDIR=$1 "$TEST_TMUX" -f/dev/null -Lpin-tmpdir list-sessions 2>&1 </dev/null)
	rc=$?
	err=$(printf '%s\n' "$err" | sed -e "s;/retmux-$uid/;/tmux-$uid/;g")
	[ "$rc" = 1 ] || fail "'$1': exit status $rc"
	[ "$err" = "$2" ] || fail "'$1': error '$err', want '$2'"
}

check sub "socket directory sub is not an absolute path"
check ./sub "socket directory ./sub is not an absolute path"
check "$DIR/sub/.." "socket directory $DIR/sub/.. contains .."
check "$DIR/../x" "socket directory $DIR/../x contains .."
check "$DIR/none" "couldn't resolve socket directory $DIR/none (No such file or directory)"
check "$DIR/sub" "error connecting to $DIR/sub/tmux-$uid/pin-tmpdir (No such file or directory)"
# A name that only starts with dots is not "..".
mkdir "$DIR/..y" || exit 1
check "$DIR/..y" "error connecting to $DIR/..y/tmux-$uid/pin-tmpdir (No such file or directory)"
check "" "error connecting to $(cd /tmp && pwd -P)/tmux-$uid/pin-tmpdir (No such file or directory)"

# -S gives the path of the socket: TMUX_TMPDIR is not read.
err=$(TMUX_TMPDIR=sub "$TEST_TMUX" -f/dev/null -S "$DIR/s" list-sessions 2>&1 </dev/null)
[ "$err" = "error connecting to $DIR/s (No such file or directory)" ] || fail "-S: '$err'"
exit 0
