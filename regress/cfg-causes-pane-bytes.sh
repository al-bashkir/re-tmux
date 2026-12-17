#!/bin/sh

# The cause of a config error that is shown in the view mode of a pane keeps
# the bytes of the text as tmux 3.8 draws them: a byte that is not valid UTF-8
# is not changed to U+FFFD before the text is written. The text goes through
# the same check as any text that is written to a screen: a byte 0x80 draws
# nothing, and a byte that starts a UTF-8 sequence takes the bytes of the
# sequence with it, also when they are not continuation bytes.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# The bytes 0x80 and 0xe9, not 0xff: the config parser of tmux 3.8 reads 0xff as
# end of file.
a=$(printf 'a\200b')
e=$(printf 'e\351fgh')

printf 'load-buffer /nonexistent/%s\nload-buffer /nonexistent/%s\n' "$a" "$e" >"$OUT/conf" ||
	fail "write conf failed"
$TEST_TMUX -f "$OUT/conf" -Ltest new-session -d -s main -x 80 -y 24 cat || fail "new-session failed"

$TMUX2 new-session -d -x 80 -y 24 -n first "sleep 100" || fail "outer new-session failed"
$TMUX2 new-window -d -n a "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer window failed"

n=0
while :; do
	got=$($TMUX2 capture-pane -p -t a | head -n 2 | sed 's/  *\[[0-9]*\/[0-9]*\]$//')
	case $got in *"/nonexistent/e"*) break ;; esac
	n=$((n + 1))
	[ $n -le 50 ] || fail "no cause in '$got'"
	sleep 0.1
done

# 0x80 draws nothing. 0xe9 starts a three byte sequence that is not valid: it
# takes the two bytes after it with it, and the text goes on.
want="$OUT/conf:1: No such file or directory: /nonexistent/ab
$OUT/conf:2: No such file or directory: /nonexistent/eh"
[ "$got" = "$want" ] || fail "causes: got '$got', want '$want'"

exit 0
