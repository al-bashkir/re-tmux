#!/bin/sh

# pane_private_modes lists the DEC private modes that are on in the pane, in
# the order of the table of the format (tmux fe384e06bc "Add pane_private_modes
# format with list of DEC private modes"). The cursor blinking mode (12) is only
# listed when the application set it, not when the cursor-style option gives it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

modes() { $TMUX display-message -p -t "$1" '#{pane_private_modes}'; }

# wait_modes PANE WANT: wait until the modes of the pane are WANT.
wait_modes() {
	i=0
	while [ "$i" -lt 50 ]; do
		[ "$(modes "$1")" = "$2" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "$1: modes '$(modes "$1")', expected '$2'"
}

$TMUX new -d -s main -x40 -y10 'sleep 100' || exit 1

# The defaults: wrap and the cursor.
wait_modes main:0.0 "7,25"

# Set in the reverse order of the table; the list is in the order of the table.
$TMUX new-window -d -t main:1 "printf '\033[?2004h\033[?1006h\033[?1004h\033[?1000h\033[?12h\033[?1h\033[?6h'; sleep 100" ||
    fail "new-window"
wait_modes main:1.0 "1,6,7,12,25,1000,1004,1006,2004"

# Reset modes leave the list.
$TMUX new-window -d -t main:2 "printf '\033[?1002h\033[?1005h\033[?25l\033[?7l'; sleep 100" ||
    fail "new-window 2"
wait_modes main:2.0 "1002,1005"

# A blinking cursor from the cursor-style option or from DECSCUSR is not mode 12.
$TMUX set -g cursor-style blinking-block
$TMUX new-window -d -t main:3 "printf '\033[1 q'; sleep 100" || fail "new-window 3"
wait_modes main:0.0 "7,25"
wait_modes main:3.0 "7,25"

# Mode 12 set by the application is listed.
$TMUX new-window -d -t main:4 "printf '\033[?12h\033[?25l'; sleep 100" || fail "new-window 4"
wait_modes main:4.0 "7,12"

$TMUX kill-server 2>/dev/null
exit 0
