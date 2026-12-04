#!/bin/sh

# A control client gets %subscription-changed for session, all windows and all
# panes subscriptions (also two for one window and two panes), once for a
# value, and again when the value changes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; cat -v "$D/out"; exit 1; }

$TMUX -f/dev/null new -d -s sess -n one -x40 -y10 cat || exit 1
$TMUX split-window -d -t sess:one cat || exit 1
(
	echo 'refresh-client -B "s1::#{session_name}"'
	echo 'refresh-client -B "w1:@*:#{window_name}"'
	echo 'refresh-client -B "w2:@*:#{window_index}"'
	echo 'refresh-client -B "p1:%*:#{pane_index}"'
	sleep 2.5
	echo 'rename-window two'
	sleep 2
) | $TMUX -C attach >"$D/out"

count() { grep -a -c "^$1\$" "$D/out"; }

[ "$(count '%subscription-changed s1 \$0 - - - : sess')" = 1 ] || fail "s1"
[ "$(count '%subscription-changed w1 \$0 @0 0 - : one')" = 1 ] || fail "w1 one"
[ "$(count '%subscription-changed w1 \$0 @0 0 - : two')" = 1 ] || fail "w1 two"
[ "$(count '%subscription-changed w2 \$0 @0 0 - : 0')" = 1 ] || fail "w2"
[ "$(count '%subscription-changed p1 \$0 @0 0 %0 : 0')" = 1 ] || fail "p1 %0"
[ "$(count '%subscription-changed p1 \$0 @0 0 %1 : 1')" = 1 ] || fail "p1 %1"
exit 0
