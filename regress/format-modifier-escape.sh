#!/bin/sh

# The arguments of a format modifier are unescaped before they are expanded,
# so that #: #, #} and ## in them mean the plain character (tmux 14fc4a06a6).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g @v 'a:b,c#d' || fail "set @v"
$TMUX set -g @w x || fail "set @w"

check() {
	got=$($TMUX display -p -- "$1") || fail "display $1 failed"
	[ "$got" = "$2" ] || fail "$1: got '$got', want '$2'"
}

# A pattern with an escaped colon matches the colon.
check '#{s/#:/-/:@v}' 'a-b,c#d'
check '#{s/#,/-/:@v}' 'a:b-c#d'
check '#{s|a|#||:@v}' ':b,c#d'
# An escaped character in the replacement is the plain character.
check '#{s/a/#:#:/:@v}' ':::b,c#d'
check '#{s/a/#,/:@v}' ',:b,c#d'
check '#{s/a/#}/:@v}' '}:b,c#d'
# Three hashes: an escaped hash, then a format.
check '#{s/b/###{@w}/:@v}' 'a:x,c#d'
check '#{s/b/#{@w}/:@v}' 'a:x,c#d'
# The marker of a trimmed string.
check '#{=/3/#:...:@v}' 'a:b:...'
check '#{=/-3/#:...:@v}' ':...c#d'
check '#{=/3/#,:@v}' 'a:b,'
check '#{R:a#,b,3}' 'a,ba,ba,b'

$TMUX kill-server 2>/dev/null
exit 0
