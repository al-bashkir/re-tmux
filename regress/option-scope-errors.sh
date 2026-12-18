#!/bin/sh

# set-option and show-options find the options of a scope from the flags (-s,
# -p, -w, -g), from the scope of the option itself, and from the target (-t).
# With no session, window or pane they say which one is missing: "no current
# X" without a target, "no such X: TARGET" with one. -g needs no target.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR

N=0
cleanup()
{
	i=0
	while [ $i -le $N ]; do
		$TEST_TMUX -f/dev/null -Lscope$i kill-server 2>/dev/null || true
		i=$((i + 1))
	done
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# bare WANT COMMAND...: run the command on a new server with no session, and
# expect this output (stdout and stderr together).
bare()
{
	want=$1
	shift
	N=$((N + 1))
	got=$($TEST_TMUX -f/dev/null -Lscope$N start-server \; "$@" 2>&1)
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}

bare 'no current session' set status on
bare 'no current session' set -s status on
bare 'no current session' show status
bare 'no current session' show
bare 'no current window' set -w automatic-rename on
bare 'no current window' set -w @q 1
bare 'no current window' show -w
bare 'no current window' show -w automatic-rename
bare 'no current pane' set -p window-style fg=red
bare 'no current pane' set -p @q 1
bare 'no current pane' set -pg @q 1
bare 'no current pane' show -p
bare 'no current pane' show -p window-style
bare 'no such session: nosuch' set -t nosuch status on
bare 'no such session: nosuch' set -t nosuch @a 1
bare 'no such session: nosuch' show -t nosuch
bare 'no such session: nosuch' show -t nosuch status
bare 'no such session: nosuch' show -t nosuch @a
bare 'no such session: nosuch' show -wt nosuch status
bare 'no such window: nosuch' set -w -t nosuch automatic-rename on
bare 'no such window: nosuch' show -w -t nosuch
bare 'no such window: nosuch' show -wt nosuch automatic-rename
bare 'no such pane: nosuch' set -p -t nosuch window-style fg=red
bare 'no such pane: nosuch' show -p -t nosuch
bare 'no such pane: nosuch' show -pt nosuch window-style
# -g and -s need no target, and a server option needs no session.
bare '' set -g status on
bare '' set -g @q 1
bare '' set -wg @q 1
bare '' set -s @a 1
bare 'on' show -s -t nosuch -v exit-empty
bare 'on' show -sv exit-empty
bare 'on' show -gv status
bare 'on' show -wgv automatic-rename

# With a session, the options are those of the current session, window and pane,
# or of the target.
TMUX="$TEST_TMUX -f/dev/null -Lscope0"
$TMUX new-session -d -s one -x 80 -y 24 -n w1 'sleep 100' || fail "new-session"
$TMUX new-window -d -t one:1 -n w2 'sleep 100' || fail "new-window"

want()
{
	[ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"
}

$TMUX set status off || fail "set status"
want "session option" "$($TMUX show -v status)" "off"
want "global session option" "$($TMUX show -gv status)" "on"
$TMUX set -t one:1 status 2 || fail "set -t status"
want "session option of the target" "$($TMUX show -t one:0 -v status)" "2"

$TMUX set -w -t one:1 monitor-activity on || fail "set -w"
want "window option of the target" "$($TMUX show -w -t one:1 -v monitor-activity)" "on"
want "window option of the other window" "$($TMUX show -w -t one:0 -v monitor-activity)" ""
# A window option set with no -w is found by its scope.
$TMUX set -t one:0 monitor-bell off || fail "set window option"
want "window option by its scope" "$($TMUX show -w -t one:0 -v monitor-bell)" "off"
want "global window option" "$($TMUX show -wgv monitor-activity)" "off"

$TMUX set -p -t one:0.0 @pane yes || fail "set -p @"
want "pane option" "$($TMUX show -p -t one:0.0 -v @pane)" "yes"
$TMUX set -p -t one:0.0 window-style fg=red || fail "set -p"
want "pane option of a window option" "$($TMUX show -p -t one:0.0 -v window-style)" "fg=red"
want "no pane option on the window" "$($TMUX show -w -t one:0 -v window-style)" ""
$TMUX set -p -g @gp 1 2>/dev/null || true

# The errors are the same with a session.
want "no such session" "$($TMUX set -t nosuch status on 2>&1)" "no such session: nosuch"
want "no such window" "$($TMUX set -w -t nosuch:9 automatic-rename on 2>&1)" \
	"no such window: nosuch:9"
want "no such pane" "$($TMUX show -p -t one:0.9 2>&1)" "no such pane: one:0.9"
want "unknown option" "$($TMUX set -t one nosuch-option on 2>&1)" "invalid option: nosuch-option"
want "-q hides the scope error" "$($TMUX set -q -t nosuch status on 2>&1)" ""

exit 0
