#!/bin/sh

# The error of a file command starts with the reason, so that the first letter
# can be made a capital without changing the name of the file.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15
cd "$D" || exit 1

$TMUX new -d || exit 1
$TMUX set-buffer abc || exit 1

# chk reason command ...
chk() {
	reason=$1
	shift
	got=$($TMUX "$@" 2>&1)
	case "$got" in
	"$reason: "*) ;;
	*) echo "$1: $got"; exit 1 ;;
	esac
}

chk "No such file or directory" load-buffer nosuchfile
chk "No such file or directory" save-buffer nosuchdir/file
# The file does not match the glob.
chk "No such file or directory" source-file nosuchfile
# The glob matches but the file cannot be opened.
touch unreadable
chmod 0 unreadable
[ -r unreadable ] || chk "Permission denied" source-file unreadable
[ -r unreadable ] || chk "Permission denied" load-buffer unreadable

exit 0
