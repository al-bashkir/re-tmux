#!/bin/sh

# A client that has set-titles on sends the title that the string expands to
# to its terminal, and sends it again when it changes. A client of a terminal
# that has the osc7 feature sends the path of the active pane. The outer pane
# shows both as its title and its path.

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

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# outer WHAT FORMAT WANT: wait (at most 5 s) until the format of the outer pane
# gives WANT.
outer()
{
	n=0
	until [ "$($TMUX2 display-message -p -t o: "$2")" = "$3" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: got '$($TMUX2 display-message -p -t o: "$2")', want '$3'"
		sleep 0.1
	done
}

$TMUX new-session -d -s s1 -x 80 -y 24 \
	"printf '\\033]7;file://localhost/tmp/one\\033\\\\'; sleep 100" ||
	fail "new-session failed"
$TMUX set -g set-titles on || fail "set-titles failed"
$TMUX set -g set-titles-string 'title:#{session_name}:é' || fail "set-titles-string failed"
$TMUX set -g terminal-features 'xterm-256color:osc7' || fail "terminal-features failed"

$TMUX2 new-session -d -s o -x 80 -y 24 \
	"env TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-session failed"

outer "title" '#{pane_title}' 'title:s1:é'
outer "path" '#{pane_path}' 'file://localhost/tmp/one'

# A new session name changes the title, and a new path of the pane changes the
# path.
$TMUX rename-session -t s1 s2 || fail "rename-session failed"
outer "renamed title" '#{pane_title}' 'title:s2:é'
$TMUX respawn-pane -k -t s2 \
	"printf '\\033]7;file://localhost/tmp/two\\033\\\\'; sleep 100" ||
	fail "respawn-pane failed"
outer "new path" '#{pane_path}' 'file://localhost/tmp/two'

exit 0
