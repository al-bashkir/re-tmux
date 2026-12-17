#!/bin/sh

# source-file -v shows the name of the file as its bytes, also when they are
# not valid UTF-8 (here 0x80 and 0xe9), and the arguments of a command that
# are not valid UTF-8 as octal escapes, as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR=$D
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	rm -rf "$D"
	exit 1
}

$TMUX new -d -x60 -y10 'sleep 100' || fail "new"

bad=$(printf 'a\200b\351')
printf 'set -g @x 1\nset -g @y "%s"\n' "$bad" >"$D/f$bad.conf"
$TMUX source-file -v "$D/f$bad.conf" >"$D/out" 2>&1
{
	printf '%s/f%s.conf:1: set-option -g @x 1\n' "$D" "$bad"
	printf '%s/f%s.conf:2: set-option -g @y a\\200b\\351\n' "$D" "$bad"
} >"$D/want"
cmp -s "$D/out" "$D/want" || fail "verbose: '$(od -c <"$D/out" | head -8)'"

$TMUX display -p alive >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
rm -rf "$D"
exit 0
