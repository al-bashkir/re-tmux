#!/bin/sh

# SHELL, VISUAL and EDITOR keep their bytes when they are not valid UTF-8 (here 0x80 and 0xe9), as
# in tmux 3.8: SHELL is the default-shell if it is an executable file, VISUAL (or EDITOR if VISUAL
# is not set) is the editor option, and the last part of its path decides the keys: vi if it has
# "vi", else emacs. VISUAL that is set decides, also when it has bytes.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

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

# start VAR=VALUE...: start a server with this environment (and no SHELL, VISUAL and EDITOR
# besides it).
start()
{
	stop_server $TMUX
	env -u SHELL -u VISUAL -u EDITOR "$@" $TMUX new-session -d -s t 'sleep 100' ||
		fail "new-session failed: $*"
}

# want NAME OPTION VALUE: the option of the server has the value (bytes).
want()
{
	got=$($TMUX show-options -gv "$2"; echo x)
	[ "$got" = "$3
x" ] || fail "$1: $2 is '$(printf '%s' "$got" | cat -v)', want '$(printf '%s' "$3" | cat -v)'"
}

b1=$(printf '\200')
b2=$(printf '\351')

# SHELL: a file that can be run, with a byte in its name.
for b in "$b1" "$b2"; do
	ln -s /bin/sh "$DIR/sh$b" || exit 1
	start "SHELL=$DIR/sh$b"
	want "shell-$(printf '%s' "$b" | od -An -tu1 | tr -d ' ')" default-shell "$DIR/sh$b"
done
# A SHELL that is not a file falls back to another shell.
start "SHELL=$DIR/none$b1"
got=$($TMUX show-options -gv default-shell)
[ "$got" != "$DIR/none$b1" ] || fail "a shell that is not there was used"

# VISUAL and EDITOR.
for b in "$b1" "$b2"; do
	n=$(printf '%s' "$b" | od -An -tu1 | tr -d ' ')
	start "VISUAL=/x$b/vi"
	want "visual-$n" editor "/x$b/vi"
	want "visual-$n" mode-keys vi
	want "visual-$n" status-keys vi
	start "EDITOR=/x$b/vi"
	want "editor-$n" editor "/x$b/vi"
	want "editor-$n" mode-keys vi
	start "VISUAL=/x$b/ed" EDITOR=vi
	want "visual-first-$n" editor "/x$b/ed"
	want "visual-first-$n" mode-keys emacs
done
exit 0
