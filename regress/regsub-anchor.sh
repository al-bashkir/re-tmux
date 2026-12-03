#!/bin/sh

# tmux e37a2e54ab "Fix regsub with anchor at start of pattern": a pattern that
# starts with ^ replaces the first match only, also when the match is empty
# (the text was cut after the first character before).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# t TEXT FORMAT EXPECTED: the format works on the user option @v set to TEXT.
t() {
	$TMUX set -g @v "$1" || exit 1
	got=$($TMUX display -p "$2")
	[ "$got" = "$3" ] || fail "$2 on '$1': got '$got', want '$3'"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

t abab '#{s/^/x/:@v}' xabab
t ab '#{s/^/>/:@v}' '>ab'
t ab '#{s/^/x/g:@v}' xab
t baab '#{s/^a*/x/:@v}' xbaab
t abab '#{s/^a/x/:@v}' xbab
t abbbc '#{s/^ab*/X/:@v}' Xc
t abab '#{s/^b/x/:@v}' abab
t abab '#{s/^(a)(b)/\2\1/:@v}' baab
t abab '#{s/^a|b/x/:@v}' xbab
t abab '#{s/b/x/:@v}' axax
t abab '#{s/a*/x/:@v}' xbxbx

$TMUX kill-server 2>/dev/null
exit 0
