#!/bin/sh

# The S: loop over sessions has sort modifiers (S/i by index, the default, S/n
# by name, S/t by activity, with r to reverse), and a second argument for the
# session of the client: #{S:all,active}.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# test_format format expected [client]
test_format() {
	if [ -n "$3" ]; then
		out=$($TMUX display-message -p -c "$3" "$1")
	else
		out=$($TMUX display-message -p "$1")
	fi
	[ "$out" = "$2" ] || fail "'$1': expected '$2', got '$out'"
}

# Created in the order b, a, c.
$TMUX new -d -s b -x40 -y5 cat || exit 1
$TMUX new -d -s a cat || exit 1
$TMUX new -d -s c cat || exit 1

test_format '#{S:#{session_name} }' 'b a c '
test_format '#{S/i:#{session_name} }' 'b a c '
test_format '#{S/ir:#{session_name} }' 'c a b '
test_format '#{S/n:#{session_name} }' 'a b c '
test_format '#{S/nr:#{session_name} }' 'c b a '
# An unknown field is the index.
test_format '#{S/x:#{session_name} }' 'b a c '
test_format '#{S/xr:#{session_name} }' 'c a b '
# By activity, the most recent first: touch a, then c.
$TMUX send-keys -t a: x
sleep 1.1
$TMUX send-keys -t c: x
sleep 0.2
test_format '#{S/t:#{session_name} }' 'c a b '
test_format '#{S/tr:#{session_name} }' 'b a c '
# No argument after a modifier gives the index again.
test_format '#{S:#{session_name} }' 'b a c '

# The second argument is for the session of the client.
$TMUX2 new -d -x40 -y5 "env TERM=xterm-256color $TMUX attach -t a" || exit 1
sleep 1
client=$($TMUX list-clients -F '#{client_name}')
[ -n "$client" ] || fail "no client"
test_format '#{S/n:#{session_name},[#{session_name}]}' '[a]bc' "$client"
test_format '#{S/nr:#{session_name},[#{session_name}]}' 'cb[a]' "$client"
test_format '#{S/n:#{session_name}}' 'abc' "$client"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
