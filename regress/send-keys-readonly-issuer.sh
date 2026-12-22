#!/bin/sh

# A read-only client must not send keys to a pane or use the copy commands
# through a key binding that names another (writable) client with -c.
# A read-only client can still enter copy mode and scroll itself, but runs
# nothing for the other client, also not a scroll.
# Fails on tmux 3.8 on purpose: C 3.8 checks only the target client (tmux fixed
# it after 3.8 in 90ac7184).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

$TMUX -f/dev/null new -d -x40 -y10 "stty raw -echo; seq 1 30; cat >$OUT" || exit 1
$TMUX set -g mode-keys vi || exit 1

# Client 0 of the outer server is writable, window 1 is read-only.
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
$TMUX2 new-window -d "env TERM=xterm-256color $TMUX -u attach -r" || exit 1
sleep 1
W=$($TMUX list-clients -F '#{client_readonly} #{client_name}' | sed -n 's/^0 //p')
[ -n "$W" ] || fail "no writable client"
[ "$($TMUX list-clients -F '#{client_readonly}' | grep -c 1)" = 1 ] || fail "no read-only client"

$TMUX bind -n F5 send-keys -c "$W" -t %0 hello || exit 1
$TMUX bind -n F6 copy-mode || exit 1
$TMUX bind -n F7 send-keys -X -c "$W" halfpage-up || exit 1
$TMUX bind -n F8 send-keys -X begin-selection || exit 1
$TMUX bind -n F9 send-keys -X halfpage-up || exit 1

# The writable client sends the keys.
$TMUX2 send-keys -t 0 F5 || exit 1
sleep 1
grep -q hello $OUT || fail "binding does not work for the writable client"
: >$OUT

# The read-only client does not.
$TMUX2 send-keys -t 1 F5 || exit 1
sleep 1
[ ! -s "$OUT" ] || fail "read-only client sent keys"

# It can use copy mode and scroll, but not select, and nothing for the other.
$TMUX2 send-keys -t 1 F6 || exit 1
sleep 1
[ "$($TMUX display -p '#{pane_in_mode}')" = 1 ] || fail "no copy mode"
$TMUX2 send-keys -t 1 F7 || exit 1
sleep 1
[ "$($TMUX display -p '#{scroll_position}')" = 0 ] || fail "scroll with -c"
$TMUX2 send-keys -t 1 F9 || exit 1
sleep 1
[ "$($TMUX display -p '#{scroll_position}')" -gt 0 ] || fail "no scroll"
$TMUX2 send-keys -t 1 F8 || exit 1
sleep 1
[ "$($TMUX display -p '#{selection_active}')" = 0 ] || fail "selection started"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
