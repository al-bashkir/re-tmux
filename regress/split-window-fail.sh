#!/bin/sh

# split-window and new-pane that fail: a size that is out of range, a split
# with no space, a bad target and an empty pane with a command give the error
# of the command and leave the window as it was. A size that is too large is
# clamped.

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

$TMUX new-session -d -x 80 -y 24 -s t sleep 100 || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"

# fresh X Y: window 1 is a new window with one pane of X by Y.
fresh()
{
	if $TMUX list-windows -t t -F '#{window_index}' | grep -qx 1; then
		$TMUX kill-window -t t:1 || fail "kill-window failed"
	fi
	$TMUX new-window -d -t t:1 sleep 100 || fail "new-window failed"
	$TMUX resize-window -t t:1 -x "$1" -y "$2" || fail "resize-window failed"
}

# sizes: the panes of the window with their size.
sizes()
{
	$TMUX list-panes -t t:1 -F '#{pane_index}:#{pane_width}x#{pane_height}' | tr '\n' ' '
}

# fails WHAT WANT ARGS...: the command fails with the text WANT, and the
# window has the same panes after it.
fails()
{
	what=$1
	want=$2
	shift 2
	before=$(sizes)
	got=$($TMUX "$@" 2>&1) && fail "$what: no error"
	[ "$got" = "$want" ] || fail "$what: got '$got', want '$want'"
	[ "$(sizes)" = "$before" ] || fail "$what: the panes changed: '$(sizes)'"
}

# works WHAT WANT ARGS...: the command works, and the panes have the sizes WANT.
works()
{
	what=$1
	want=$2
	shift 2
	$TMUX "$@" || fail "$what: failed"
	[ "$(sizes)" = "$want" ] || fail "$what: got '$(sizes)', want '$want'"
}

fresh 80 24
fails "-l -5" "invalid tiled geometry too small" split-window -d -t t:1 -l -5 sleep 100
fails "-l abc" "invalid tiled geometry invalid" split-window -d -t t:1 -l abc sleep 100
fails "-p abc" "invalid tiled geometry invalid" split-window -d -t t:1 -p abc sleep 100
fails "-p 101" "invalid tiled geometry too large" split-window -d -t t:1 -p 101 sleep 100
fails "bad target" "can't find pane: 99" split-window -d -t 99 sleep 100
fails "-I and a command" "command cannot be given for empty pane" split-window -d -t t:1 -I 'sleep 1'
fails "new-pane -x" "position too small" new-pane -d -t t:1 -x -5 sleep 100
fails "bad flag" "command new-pane: unknown flag -w" new-pane -d -t t:1 -w 20 sleep 100

# A size that is too large is clamped: the new pane has the space that is left,
# and the old pane keeps one line or column.
fresh 80 24
works "-l 99999" '0:80x1 1:80x22 ' split-window -d -t t:1 -l 99999 sleep 100
fresh 80 24
works "-l 100%" '0:80x1 1:80x22 ' split-window -d -t t:1 -l 100% sleep 100
fresh 80 24
works "-h -l 99999" '0:1x24 1:78x24 ' split-window -d -h -t t:1 -l 99999 sleep 100
fresh 80 24
works "-l 0" '0:80x22 1:80x1 ' split-window -d -t t:1 -l 0 sleep 100
fresh 80 24
works "-l 5%" '0:80x22 1:80x1 ' split-window -d -t t:1 -l 5% sleep 100
fresh 80 24
works "-p 30" '0:80x16 1:80x7 ' split-window -d -t t:1 -p 30 sleep 100
fresh 80 24
works "-f -l 5" '0:80x18 1:80x5 ' split-window -d -f -t t:1 -l 5 sleep 100
fresh 80 24
works "-b -l 5" '0:80x5 1:80x18 ' split-window -d -b -t t:1 -l 5 sleep 100
fresh 80 24
works "-h -f -l 5" '0:74x24 1:5x24 ' split-window -d -h -f -t t:1 -l 5 sleep 100

# No space: a window of 5 lines has space for one split (2 lines each with the
# border), not for a second one in the same pane.
fresh 80 5
works "first split" '0:80x2 1:80x2 ' split-window -d -t t:1.0 sleep 100
fails "no space" "no space for a new pane" split-window -d -t t:1.0 sleep 100
fails "no space -b" "no space for a new pane" split-window -d -b -t t:1.0 sleep 100
fails "no space -l" "no space for a new pane" split-window -d -t t:1.0 -l 1 sleep 100

exit 0
