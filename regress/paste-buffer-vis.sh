#!/bin/sh

# paste-buffer passes the buffer through vis(3), so control characters (here
# the bracket end sequence) cannot end a bracketed paste early. Backslashes
# and UTF-8 stay as they are. -S writes the buffer unchanged.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

$TMUX -f/dev/null new -d -x40 -y10 "stty raw -echo; cat >$OUT" || exit 1
sleep 1
$TMUX set-buffer "$(printf 'a\033[201~b\\c\344\270\255d')" || exit 1

$TMUX paste-buffer || exit 1
$TMUX paste-buffer -S || exit 1
sleep 1
# The pane writes both pastes into the file, one after the other.
[ "$(od -An -c $OUT | tr -s ' ' | tr -d '\n')" = ' a ^ [ [ 2 0 1 ~ b \ c 344 270 255 d a 033 [ 2 0 1 ~ b \ c 344 270 255 d' ] || { od -c $OUT; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
