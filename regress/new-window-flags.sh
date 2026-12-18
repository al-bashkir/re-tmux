#!/bin/sh

# new-window: the name is a format and it is expanded once, -S with a name
# that two windows have is an error, -k replaces the window at the index and
# without it an index in use is an error, -e puts variables in the
# environment of the command, -P prints the window with the default or the -F
# format, and -d keeps the current window.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# chk WHAT WANT: the windows with their index, name and active flag.
chk()
{
	got=$($TMUX list-windows -t s -F '#{window_index}:#{window_name}#{?window_active,*,}' |
		tr '\n' ' ') || fail "$1: list-windows failed"
	[ "$got" = "$2 " ] || fail "$1: got '$got', want '$2 '"
}

$TMUX new-session -d -x 80 -y 24 -s s -n zero sleep 100 ||
	fail "new-session failed"

# The name is expanded as a format.
$TMUX new-window -d -t s:1 -n 'w-#{session_name}' sleep 100 ||
	fail "new-window with a format name failed"
chk "format name" "0:zero* 1:w-s"

# -S -n selects the window with the name that the format gives.
$TMUX new-window -S -n 'w-#{session_name}' sleep 100 ||
	fail "-S -n with a format name failed"
chk "-S -n format" "0:zero 1:w-s*"

# Two windows with the same name: -S -n is an error, and nothing changes.
$TMUX new-window -d -t s:2 -n w-s sleep 100 || fail "new-window w-s failed"
chk "two windows" "0:zero 1:w-s* 2:w-s"
got=$($TMUX new-window -S -n w-s sleep 100 2>&1)
[ "$got" = "multiple windows named w-s" ] || fail "-S -n twice: '$got'"
if $TMUX new-window -S -n w-s sleep 100 2>/dev/null; then
	fail "-S -n with two windows did not fail"
fi
chk "after the error" "0:zero 1:w-s* 2:w-s"

# An index in use is an error, and -k replaces the window.
got=$($TMUX new-window -d -t s:2 -n new sleep 100 2>&1)
[ "$got" = "create window failed: index 2 in use" ] || fail "index in use: '$got'"
chk "index in use" "0:zero 1:w-s* 2:w-s"
$TMUX new-window -dk -t s:2 -n killed sleep 100 || fail "new-window -k failed"
chk "-k" "0:zero 1:w-s* 2:killed"
# -k on the current window: the new window is the current one.
$TMUX new-window -k -t s:1 -n cur sleep 100 || fail "new-window -k of the current failed"
chk "-k current" "0:zero 1:cur* 2:killed"

# -P prints the new window: the default format, and -F.
got=$($TMUX new-window -d -P -t s:5 -n six sleep 100) || fail "new-window -P failed"
[ "$got" = "s:5.0" ] || fail "-P: '$got'"
got=$($TMUX new-window -d -P -F '#{window_index}:#{window_name}:#{pane_index}' \
	-t s:6 -n seven sleep 100) || fail "new-window -P -F failed"
[ "$got" = "6:seven:0" ] || fail "-P -F: '$got'"
# The last -F wins.
got=$($TMUX new-window -d -P -F x -F '#{window_index}' -t s:7 -n eight sleep 100) ||
	fail "new-window -P -F -F failed"
[ "$got" = "7" ] || fail "-P -F -F: '$got'"
chk "-P" "0:zero 1:cur* 2:killed 5:six 6:seven 7:eight"

# Without -d the new window is the current window.
$TMUX new-window -n last sleep 100 || fail "new-window failed"
chk "no -d" "0:zero 1:cur 2:killed 3:last* 5:six 6:seven 7:eight"

# -e: the variables are in the environment of the command, the last of two
# with the same name wins, and text with no = does nothing.
$TMUX new-window -d -t s:9 -e A=1 -e 'B=a b' -e A=2 -e C \
	"printenv A B > $OUT/env; printenv C > $OUT/env2; echo done >> $OUT/env; sleep 100" ||
	fail "new-window -e failed"
n=0
while ! grep -q done "$OUT/env" 2>/dev/null; do
	n=$((n + 1))
	[ $n -lt 200 ] || fail "the command did not run"
	sleep 0.05
done
got=$(tr '\n' '|' <"$OUT/env")
[ "$got" = "2|a b|done|" ] || fail "-e: '$got'"
[ ! -s "$OUT/env2" ] || fail "-e C set C"

# -E with a command is an error, an empty command is not.
got=$($TMUX new-window -d -E sleep 100 2>&1)
[ "$got" = "command cannot be given for empty pane" ] || fail "-E command: '$got'"
$TMUX new-window -d -E '' || fail "new-window -E '' failed"

exit 0
