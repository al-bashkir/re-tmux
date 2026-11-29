#!/bin/sh

# #{l:...} returns its argument without expansion, with #, #} etc.
# unescaped outside nested #{}.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1

check() {
	out=$($TMUX display -p "$1") || exit 1
	[ "$out" = "$2" ] || { echo "'$1': expected '$2', got '$out'"; exit 1; }
}
check '#{l:1}' '1'
check '#{l:a#,b}' 'a,b'
check '#{l:#{session_name}}' '#{session_name}'

$TMUX kill-server 2>/dev/null
exit 0
