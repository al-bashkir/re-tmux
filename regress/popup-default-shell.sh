#!/bin/sh

# display-popup with no command and an empty default-command runs the
# default-shell of the session, when that is a path to an executable file.
# Else it runs /bin/sh.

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

# shown: whether the outer screen shows a popup (the corner of its border).
shown() { $TMUX2 capture-pane -p | grep -q '┌'; }

# gone WHAT: wait (at most 5 s) until the popup is closed.
gone()
{
	n=0
	while shown; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the popup is not closed"
		sleep 0.1
	done
}

# result WHAT WANT: wait (at most 5 s) for the file $OUT/r to have the text.
result()
{
	n=0
	while [ "$(cat "$OUT/r" 2>/dev/null)" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: got '$(cat "$OUT/r" 2>/dev/null)', want '$2'"
		sleep 0.1
	done
}

# wait_shown WHAT: wait (at most 5 s) until the outer screen shows a popup.
wait_shown()
{
	n=0
	until shown; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: no popup"
		sleep 0.1
	done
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

# An executable file runs as the shell.
printf '#!/bin/sh\necho shell >"%s/r"\n' "$OUT" >"$OUT/myshell" || fail "write myshell"
chmod +x "$OUT/myshell" || fail "chmod"
$TMUX set -g default-shell "$OUT/myshell" || fail "set default-shell"
$TMUX display-popup -c "$C" -E || fail "default-shell"
result "default-shell" shell
gone "default-shell"
rm "$OUT/r"

# A file that is gone, and a file that is not executable any more, give
# /bin/sh: the popup stays open with a shell, which gets a command from the
# outer client. (The option takes only a shell that is good when it is set.)
for how in "rm -f" "chmod -x"; do
	printf '#!/bin/sh\necho shell >"%s/r"\n' "$OUT" >"$OUT/badshell" || fail "write badshell"
	chmod +x "$OUT/badshell" || fail "chmod"
	$TMUX set -g default-shell "$OUT/badshell" || fail "set default-shell ($how)"
	$how "$OUT/badshell" || fail "$how"
	$TMUX display-popup -c "$C" -E >"$OUT/err" 2>&1 &
	wait_shown "bad default-shell ($how)"
	sleep 0.3
	$TMUX2 send-keys "echo fallback >$OUT/r" Enter || fail "send-keys ($how)"
	result "bad default-shell ($how)" fallback
	$TMUX2 send-keys "exit" Enter || fail "send exit ($how)"
	gone "bad default-shell ($how)"
	rm "$OUT/r"
done

exit 0
