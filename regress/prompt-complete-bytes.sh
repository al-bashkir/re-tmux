#!/bin/sh
# Fails on tmux 3.8 on purpose: there the common start can end inside a UTF-8 character.

# Tab completion of a command in a prompt works on the bytes of the word and
# of the command aliases, also when they are not valid UTF-8 (here 0x80, 0xe9
# and the lead byte 0xc3 of a character that is cut): a word matches an alias
# with the same bytes, the completion has the bytes of the alias, and the
# common start of two aliases ends at a whole UTF-8 character. The text of the
# prompt reaches the command as %1.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX_TMPDIR=$D
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$D"
	exit 1
}

$TMUX new -d -x60 -y10 cat || fail "new"
$TMUX set -s escape-time 0 || fail "escape-time"
$TMUX set -s 'command-alias[100]' "$(printf 'z\200y=set -g @v 1')" || fail "alias 100"
$TMUX set -s 'command-alias[101]' "$(printf 'q\351z=set -g @v 2')" || fail "alias 101"
$TMUX set -s 'command-alias[102]' "$(printf 'xb\200c=set -g @v 3')" || fail "alias 102"
$TMUX set -s 'command-alias[103]' "$(printf 'xb\200d=set -g @v 4')" || fail "alias 103"
$TMUX set -s 'command-alias[104]' 'xa-é=set -g @v 5' || fail "alias 104"
$TMUX set -s 'command-alias[105]' 'xa-è=set -g @v 6' || fail "alias 105"
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || fail "attach"
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no client"
	sleep 0.1
done

# t NAME INITIAL TYPED WANT: open a prompt with the text INITIAL, type TYPED,
# press Tab and Enter; the prompt sets @r to its text. WANT is the text
# (a printf format) that the prompt has after the Tab.
t()
{
	$TMUX set -gu @r || fail "$1: unset"
	if [ -n "$2" ]; then
		$TMUX command-prompt -b -p '>' -I "$(printf "$2")" 'set -g @r %1' || fail "$1: command-prompt"
	else
		$TMUX command-prompt -b -p '>' 'set -g @r %1' || fail "$1: command-prompt"
	fi
	n=0
	while ! $TMUX2 capture-pane -p | tail -1 | grep -q '^>'; do
		n=$((n + 1))
		[ $n -lt 100 ] || fail "$1: no prompt"
		sleep 0.1
	done
	[ -z "$3" ] || $TMUX2 send-keys -l "$3"
	$TMUX2 send-keys Tab
	$TMUX2 send-keys Enter
	n=0
	while [ -z "$($TMUX show -gqv @r 2>/dev/null)" ]; do
		n=$((n + 1))
		[ $n -lt 50 ] || break
		sleep 0.1
	done
	$TMUX show -gqv @r >"$D/out" 2>&1
	printf "$4\n" >"$D/want"
	cmp -s "$D/out" "$D/want" || fail "$1: '$(od -c <"$D/out" | head -3)'"
}

t "typed word, alias with a byte" "" z 'z\200y'
t "word with a byte, alias with the byte" 'z\200' "" 'z\200y'
t "word that ends in a lead byte" 'q\351' "" 'q\351z'
t "common start of two aliases" "" xb 'xb\200'
t "common start ends in a character" "" xa 'xa-'

$TMUX display -p alive >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
rm -rf "$D"
exit 0
