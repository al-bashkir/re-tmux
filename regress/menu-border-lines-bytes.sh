#!/bin/sh

# Fails on tmux 3.8 on purpose: display-popup is a pane after tmux 3.8, so its error names pane-border-lines.
#
# The error of display-menu -b and display-popup -b for a value that is not a
# border style keeps the bytes of the value, also when they are not valid
# UTF-8 (here 0x80 and 0xe9).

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

$TMUX new -d -x60 -y10 -s one cat || fail "new"
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || fail "attach"
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no client"
	sleep 0.1
done

bad=$(printf 'a\200b\351')
$TMUX display-menu -b "$bad" x y z >"$D/out" 2>&1
printf 'menu-border-lines unknown value: %s\n' "$bad" >"$D/want"
cmp -s "$D/out" "$D/want" || fail "menu: '$(od -c <"$D/out" | head -3)'"

$TMUX display-popup -b "$bad" true >"$D/out" 2>&1
printf 'pane-border-lines unknown value: %s\n' "$bad" >"$D/want"
cmp -s "$D/out" "$D/want" || fail "popup: '$(od -c <"$D/out" | head -3)'"

$TMUX display -p alive >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
rm -rf "$D"
exit 0
