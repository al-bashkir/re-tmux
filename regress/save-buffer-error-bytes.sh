#!/bin/sh

# The error of save-buffer for a path that cannot be written has the bytes of
# the path, also when they are not valid UTF-8 (here 0x80 and 0xe9).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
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
$TMUX set-buffer hello || fail "set-buffer"

bad=$(printf 'a\200b\351')
$TMUX save-buffer "$D/nodir/$bad" >"$D/out" 2>&1
printf 'No such file or directory: %s/nodir/%s\n' "$D" "$bad" >"$D/want"
cmp -s "$D/out" "$D/want" || fail "save: '$(od -c <"$D/out" | head -6)'"

$TMUX save-buffer -a "$D/nodir/$bad" >"$D/out" 2>&1
cmp -s "$D/out" "$D/want" || fail "append: '$(od -c <"$D/out" | head -6)'"

$TMUX display -p alive >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
rm -rf "$D"
exit 0
