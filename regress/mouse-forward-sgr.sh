#!/bin/sh

# A click on a pane whose application asked for SGR mouse mode is passed on
# as exactly ESC [ < b ; x ; y M (no byte missing, no extra NUL).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

# The pane turns on mouse reporting with SGR encoding, then shows its input.
$TMUX -f/dev/null new -d -x40 -y10 \
	"printf '\033[?1000h\033[?1006h'; stty raw -echo; cat -v" || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 -f/dev/null new -d -x40 -y11 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
# Click column 3, row 2 of the inner pane (the outer pane has no offset).
$TMUX2 send-keys -l "$(printf '\033[<0;3;2M\033[<0;3;2m')"
sleep 1
got=$($TMUX capture-pane -p | head -1)

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
# The whole line: an extra NUL would show as ^@, a missing byte as a short line.
[ "$got" = '^[[<0;3;2M^[[<0;3;2m' ] || { echo "pane got: [$got]"; exit 1; }
exit 0
