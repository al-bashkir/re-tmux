#!/bin/sh

# A hook monitor (set-hook -B) belongs to the options that hold its hook: when the window or the
# pane that has them ends, the monitor ends with them, the hooks of the other objects go on, and
# the server stays up (tmux 3.8 frees the monitor where it frees the options of the object).
# The format of each monitor is the name of the session, so rename-session is the change.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
HOME="$OUT"
export TMUX_TMPDIR HOME
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	cd /
	$TMUX kill-server 2>/dev/null
	rm -rf "$OUT"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# A client that stops on a panic leaves a file in the directory where it runs.
cd "$OUT" || exit 1

# val OPTION: the value of a global option, or an error text.
val() { $TMUX show -gv "$1" 2>&1; }

# wait_for OPTION TEXT: wait (at most 6 s) until the global option has the value.
wait_for()
{
	i=0
	while [ $i -lt 30 ]; do
		[ "$(val "$1")" = "$2" ] && return 0
		i=$((i + 1))
		sleep 0.2
	done
	fail "$1 is '$(val "$1")', not '$2'"
}

$TMUX new -d -x80 -y24 -s one 'sleep 100' || fail "new-session"
$TMUX split-window -d -t one:0 'sleep 100' || fail "split-window"
$TMUX new-window -d -t one 'sleep 100' || fail "new-window"
$TMUX split-window -d -t one:1 'sleep 100' || fail "split-window 1"
W=$($TMUX list-windows -t one -F '#{window_id}' | tail -1)
PW=$($TMUX list-panes -t "$W" -F '#{pane_id}' | tail -1)
P0=$($TMUX list-panes -t one:0 -F '#{pane_id}' | head -1)

# A monitor in the options of a window, of a pane of that window, of a pane of the other window,
# and of the session.
$TMUX set-hook -w -t "$W" -B '@h_win::#{session_name}' 'set -g @o_win "#{hook_value}"' ||
	fail "set-hook -w -B"
$TMUX set-hook -p -t "$PW" -B '@h_pane::#{session_name}' 'set -g @o_pane "#{hook_value}"' ||
	fail "set-hook -p -B"
$TMUX set-hook -p -t "$P0" -B '@h_pane0::#{session_name}' 'set -g @o_pane0 "#{hook_value}"' ||
	fail "set-hook -p -B pane 0"
$TMUX set-hook -t one -B '@h_sess::#{session_name}' 'set -g @o_sess "#{hook_value}"' ||
	fail "set-hook -B"
[ "$($TMUX show-hooks -w -t "$W" -B)" = '@h_win::#{session_name}' ] ||
	fail "window list: $($TMUX show-hooks -w -t "$W" -B)"
[ "$($TMUX show-hooks -p -t "$PW" -B)" = '@h_pane::#{session_name}' ] ||
	fail "pane list: $($TMUX show-hooks -p -t "$PW" -B)"
[ "$($TMUX show-hooks -t one -B)" = '@h_sess::#{session_name}' ] ||
	fail "session list: $($TMUX show-hooks -t one -B)"

# The first value is not a change; all four hooks run for the new name.
sleep 1.5
$TMUX rename-session two || fail "rename-session two"
wait_for @o_win two
wait_for @o_pane two
wait_for @o_pane0 two
wait_for @o_sess two

# The window ends, with its pane: its monitors end, the others go on.
$TMUX kill-window -t "$W" || fail "kill-window"
$TMUX rename-session three || fail "rename-session three"
wait_for @o_pane0 three
wait_for @o_sess three
sleep 2.5
[ "$(val @o_win)" = two ] || fail "the monitor of the window ran: $(val @o_win)"
[ "$(val @o_pane)" = two ] || fail "the monitor of the pane ran: $(val @o_pane)"
[ "$($TMUX display-message -p ok)" = ok ] || fail "the server is gone"

# A pane ends alone: its monitor ends and the monitor of the session stays.
$TMUX kill-pane -t "$P0" || fail "kill-pane"
$TMUX rename-session four || fail "rename-session four"
wait_for @o_sess four
sleep 2.5
[ "$(val @o_pane0)" = three ] || fail "the monitor of the pane ran: $(val @o_pane0)"
[ "$($TMUX show-hooks -t four -B)" = '@h_sess::#{session_name}' ] ||
	fail "session list at the end: $($TMUX show-hooks -t four -B)"
[ "$($TMUX display-message -p ok)" = ok ] || fail "the server is gone at the end"

exit 0
