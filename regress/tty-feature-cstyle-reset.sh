#!/bin/sh

# A terminal that has Ss and Se in its terminfo entry keeps its own Se when
# the cstyle feature is added (tmux de69122034): some terminals take a
# different sequence to put the cursor back to its default style. The client
# runs in an outer tmux that records what the client writes to its terminal.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

# foot has Se=\E[ q in its terminfo entry, xterm has Se=\E[2 q.
[ -e /usr/share/terminfo/f/foot ] || [ -e /usr/lib/terminfo/f/foot ] ||
	[ -e /etc/terminfo/f/foot ] || { echo "no foot terminfo: skipped"; exit 0; }

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

# The pane sets a blinking bar (DECSCUSR 5), so the client must reset the
# style when it leaves.
$TMUX -f/dev/null new -d -x40 -y10 "printf '\\033[5 q'; sleep 100" || exit 1
$TMUX set -s terminal-features 'foot:cstyle' || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "sleep 1; env TERM=foot $TMUX attach" || exit 1
$TMUX2 pipe-pane -O "cat >$OUT" || exit 1
sleep 4
$TMUX detach-client || exit 1
sleep 1

keep=$(grep -ac '\[ q' "$OUT")
changed=$(grep -ac '\[2 q' "$OUT")

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$keep" -gt 0 ] || { echo "the Se of the terminfo entry was not written"; exit 1; }
[ "$changed" -eq 0 ] || { echo "the Se of the cstyle feature replaced it"; exit 1; }
exit 0
