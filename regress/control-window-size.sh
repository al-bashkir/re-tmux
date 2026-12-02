#!/bin/sh

# refresh-client -C @window:WxH sets the size that a control client has for one
# window, and -C @window: removes it again (tmux 2711780dff keeps these sizes in
# the control state of the client). The window follows the size of its client; a
# size for a window that does not exist is kept and does no harm.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
OUT=$(mktemp)
trap "rm -f $TMP $OUT" 0 1 15

$TMUX -f/dev/null new -d || exit 1
sleep 1
cat <<EOF|$TMUX -C a >$TMP
ls -F':#{window_width} #{window_height}'
refresh -C @0:60x20
ls -F':#{window_width} #{window_height}'
refresh -C @7:30x10
refresh -C @0:
ls -F':#{window_width} #{window_height}'
refresh -C @0:
refresh -C @0:50x15
ls -F':#{window_width} #{window_height}'
EOF
grep ^: $TMP >$OUT
printf ":80 24\n:60 20\n:80 24\n:50 15\n"|cmp -s $OUT - || {
	cat $OUT
	$TMUX kill-server 2>/dev/null
	exit 1
}
$TMUX kill-server 2>/dev/null

exit 0
