#!/bin/sh

# paste-buffer: the top buffer or the one that -b names goes to the pane; a
# line feed is replaced by a carriage return, by the text of -s, or kept with
# -r; -p brackets the paste if the pane has asked for it (and does not if it
# has not); -d deletes the buffer. A missing buffer, a bad target and a bad
# argument give the error of the command.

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

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# shows TARGET WANT: wait (at most 5 s) until the lines of the pane that are
# not empty, joined with |, are WANT ("ready" is the first line).
shows()
{
	n=0
	while :; do
		got=$($TMUX capture-pane -p -t "$1" | grep -v '^$' | sed 's/^  *//; s/  *$//' | paste -s -d '|' -)
		[ "$got" = "ready${2:+|$2}" ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1 shows '$got', want 'ready${2:+|$2}'"
		sleep 0.1
	done
}

# The pane shows the bytes that it gets (cat -v writes a carriage return as
# ^M). Pane 0 asked for bracketed paste, pane 1 did not.
$TMUX new-session -d -s t -x 80 -y 24 "printf '\\033[?2004h'; stty raw -echo; echo ready; cat -v" ||
	fail "new-session failed"
$TMUX split-window -d -t t:0 "stty raw -echo; echo ready; cat -v" || fail "split-window failed"
$TMUX set -g status off || fail "set status failed"
$TMUX set-buffer -b one 'a
b
' || fail "set-buffer failed"
$TMUX set-buffer -b two 'c' || fail "set-buffer two failed"
shows t:0.0 ''
shows t:0.1 ''

# The line feeds become carriage returns.
$TMUX paste-buffer -b one -t t:0.0 || fail "paste-buffer failed"
shows t:0.0 'a^Mb^M'
# -r keeps them (the lines are now one under the other).
$TMUX paste-buffer -r -b two -t t:0.1 || fail "paste-buffer -r failed"
shows t:0.1 'c'
$TMUX paste-buffer -r -b one -t t:0.1 || fail "paste-buffer -r one failed"
shows t:0.1 'ca|b'
# -s sets the separator, also the empty one.
$TMUX paste-buffer -s '#' -b one -t t:0.0 || fail "paste-buffer -s failed"
shows t:0.0 'a^Mb^Ma#b#'
$TMUX paste-buffer -s '' -b one -t t:0.1 || fail "paste-buffer -s '' failed"
shows t:0.1 'ca|b|ab'

# -p: the paste is in brackets if the pane asked for it; if not, it is not.
$TMUX respawn-pane -k -t t:0.0 "printf '\\033[?2004h'; stty raw -echo; echo ready; cat -v" ||
	fail "respawn-pane failed"
shows t:0.0 ''
$TMUX paste-buffer -p -b two -t t:0.0 || fail "paste-buffer -p failed"
shows t:0.0 '^[[200~c^[[201~'
$TMUX respawn-pane -k -t t:0.1 "stty raw -echo; echo ready; cat -v" || fail "respawn-pane 1 failed"
shows t:0.1 ''
$TMUX paste-buffer -p -b two -t t:0.1 || fail "paste-buffer -p without bracket failed"
shows t:0.1 'c'

# Without -b the top buffer: the newest buffer that has no name of its own (a
# buffer that -b names is not used).
$TMUX set-buffer 'top' || fail "set-buffer top failed"
$TMUX paste-buffer -t t:0.1 || fail "paste-buffer top failed"
shows t:0.1 'ctop'
want "buffers" "$($TMUX list-buffers -F '#{buffer_name}' | sort | tr '\n' ' ')" "buffer0 one two "

# -d deletes the buffer after the paste (only the one that was pasted).
$TMUX paste-buffer -d -b two -t t:0.1 || fail "paste-buffer -d failed"
shows t:0.1 'ctopc'
want "-d" "$($TMUX list-buffers -F '#{buffer_name}' | sort | tr '\n' ' ')" "buffer0 one "
$TMUX paste-buffer -d -t t:0.1 || fail "paste-buffer -d top failed"
shows t:0.1 'ctopctop'
want "-d top" "$($TMUX list-buffers -F '#{buffer_name}' | tr '\n' ' ')" "one "

# Errors.
want "no buffer" "$(err paste-buffer -b nosuch -t t:0.1)" "no buffer nosuch"
want "bad target" "$(err paste-buffer -b one -t t:0.9)" "can't find pane: 9"
want "bad flag" "$(err paste-buffer -x)" "command paste-buffer: unknown flag -x"
want "argument" "$(err paste-buffer extra)" "command paste-buffer: too many arguments (need at most 0)"
$TMUX delete-buffer -b one || fail "delete-buffer failed"
# No buffer without -b is not an error: nothing is pasted.
$TMUX paste-buffer -t t:0.1 || fail "paste-buffer without a buffer failed"
shows t:0.1 'ctopctop'

exit 0
