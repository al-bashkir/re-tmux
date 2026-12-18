#!/bin/sh

# The directory of the socket, made from TMUX_TMPDIR and the user id (tmux-UID in tmux 3.8,
# retmux-UID in retmux: the texts below have the tmux name): the error for a TMUX_TMPDIR that is
# a file, for a file or a link in place of the directory, and for a directory that other users can
# use (the o+rwx bits); a directory with the group bits is good. A new directory has the mode
# 0700, also with umask 0. A link in TMUX_TMPDIR is resolved, "." and "//" are cut, and a name
# with ":" keeps it. No server starts, and the label has a name of its own.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL
unset TMUX

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap 'rm -rf "$DIR"' 0 1 15
uid=$(id -u)

fail()
{
	echo "$*" >&2
	exit 1
}

# run TMUX_TMPDIR: list the sessions with the label "pin": the error goes to $DIR/err with the
# name of the directory of the socket as in tmux 3.8, and the exit status is in $rc.
run()
{
	TMUX_TMPDIR=$1 "$TEST_TMUX" -f/dev/null -Lpin list-sessions >"$DIR/out" 2>"$DIR/err.raw" </dev/null
	rc=$?
	sed -e "s;/retmux-$uid;/tmux-$uid;g" "$DIR/err.raw" >"$DIR/err"
	[ ! -s "$DIR/out" ] || fail "output on stdout: $(cat "$DIR/out")"
}

# want WHAT TEXT: the exit status is 1 and the error is the text.
want()
{
	[ "$rc" = 1 ] || fail "$1: exit status $rc"
	[ "$(cat "$DIR/err")" = "$2" ] || fail "$1: error '$(cat "$DIR/err")', want '$2'"
}

# fresh NAME: a new empty directory for TMUX_TMPDIR.
fresh()
{
	T="$DIR/$1"
	mkdir "$T" || exit 1
}

# both MODE: the directory of the socket, with the names of tmux and of retmux, with the mode.
both()
{
	for name in tmux retmux; do
		mkdir "$T/$name-$uid" || exit 1
		chmod "$1" "$T/$name-$uid" || exit 1
	done
}

# TMUX_TMPDIR is a file: the directory cannot be made.
: >"$DIR/file"
run "$DIR/file"
want "a file" "couldn't create directory $DIR/file/tmux-$uid (Not a directory)"

# A file in place of the directory.
fresh f
: >"$T/tmux-$uid"
: >"$T/retmux-$uid"
run "$T"
want "file" "$T/tmux-$uid is not a directory"

# A link in place of the directory: the link is not followed.
fresh l
mkdir "$DIR/real" || exit 1
ln -s "$DIR/real" "$T/tmux-$uid" || exit 1
ln -s "$DIR/real" "$T/retmux-$uid" || exit 1
run "$T"
want "link" "$T/tmux-$uid is not a directory"

# A directory that other users can use.
for mode in 701 704 707 777; do
	fresh "m$mode"
	both "$mode"
	run "$T"
	want "mode $mode" "directory $T/tmux-$uid has unsafe permissions"
done

# A directory with the group bits, or only the owner bits, is good: only the socket is missing.
for mode in 700 710 750 770; do
	fresh "g$mode"
	both "$mode"
	run "$T"
	want "mode $mode" "error connecting to $T/tmux-$uid/pin (No such file or directory)"
done

# A new directory: mode 0700, also with umask 0.
fresh new
(
	umask 0
	TMUX_TMPDIR=$T "$TEST_TMUX" -f/dev/null -Lpin list-sessions >/dev/null 2>&1 </dev/null
)
[ "$(ls "$T" | wc -l)" = 1 ] || fail "new: the directories are $(ls "$T")"
for d in "$T"/*; do
	[ "$(stat -c %a "$d")" = 700 ] || fail "new: mode $(stat -c %a "$d"), want 700"
done

# A link in TMUX_TMPDIR is resolved, and "." and "//" are cut.
fresh r
ln -s "$T" "$DIR/rlink" || exit 1
run "$DIR/rlink"
want "link in TMUX_TMPDIR" "error connecting to $T/tmux-$uid/pin (No such file or directory)"
run "$T/./"
want "dot" "error connecting to $T/tmux-$uid/pin (No such file or directory)"
run "$DIR//r///"
want "slashes" "error connecting to $T/tmux-$uid/pin (No such file or directory)"

# A name with ":" is one directory.
fresh "a:b"
run "$T"
want "colon" "error connecting to $T/tmux-$uid/pin (No such file or directory)"

# A label with a "/" is a path in the directory.
TMUX_TMPDIR=$T "$TEST_TMUX" -f/dev/null -Lsub/x list-sessions >/dev/null 2>"$DIR/err.raw" </dev/null
sed -e "s;/retmux-$uid;/tmux-$uid;g" "$DIR/err.raw" >"$DIR/err"
[ "$(cat "$DIR/err")" = "error connecting to $T/tmux-$uid/sub/x (No such file or directory)" ] ||
	fail "label with a slash: '$(cat "$DIR/err")'"
exit 0
