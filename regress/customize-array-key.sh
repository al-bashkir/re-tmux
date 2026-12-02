#!/bin/sh

# The a key of customize mode changes the key of an item of an array option
# (tmux 20ef19b42f): the prompt has the old key, the value moves to the new key
# and the old item goes, and nothing happens if the new key is already used.
# The description of an item says "key", not "index".

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX2 capture-pane -p -t a
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}
count() { $TMUX2 capture-pane -p -t a | grep -c "$1"; }

$TMUX new -d -x80 -y40 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -s user-keys[zoom] 'zz' || exit 1
$TMUX set -s user-keys[3] 'three' || exit 1
$TMUX2 new -d -x80 -y40 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Open Server Options and user-keys, and go to user-keys[zoom].
$TMUX customize-mode -f '#{==:#{option_name},user-keys}' || fail "customize-mode"
sleep 1
$TMUX2 send-keys Right Down Right Down Down
sleep 1
[ "$(count 'This is an array option, key zoom.')" = 1 ] || fail "no description with the key"

# The prompt has the key.
$TMUX2 send-keys a
sleep 1
[ "$(count '(user-keys\[zoom\]) zoom')" = 1 ] || fail "no prompt with the key"

# A new key moves the value.
$TMUX2 send-keys C-u mykey Enter
sleep 1
[ "$($TMUX show -s user-keys | tr '\n' '|')" = 'user-keys[3] three|user-keys[mykey] zz|' ] ||
	fail "after the change: $($TMUX show -s user-keys | tr '\n' '|')"

# A key that is used already changes nothing.
$TMUX2 send-keys a
sleep 1
$TMUX2 send-keys C-u 3 Enter
sleep 1
[ "$($TMUX show -s user-keys | tr '\n' '|')" = 'user-keys[3] three|user-keys[mykey] zz|' ] ||
	fail "after a used key: $($TMUX show -s user-keys | tr '\n' '|')"

# An empty key changes nothing.
$TMUX2 send-keys a
sleep 1
$TMUX2 send-keys C-u Enter
sleep 1
[ "$($TMUX show -s user-keys | tr '\n' '|')" = 'user-keys[3] three|user-keys[mykey] zz|' ] ||
	fail "after an empty key: $($TMUX show -s user-keys | tr '\n' '|')"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
