#!/bin/sh

# capture-pane -P gives the bytes of an escape sequence that the parser has
# not finished (the bytes since the last ground state), and nothing if there is
# none. With -C the bytes below a space and the backslash are written as \NNN
# in octal. The other flags that choose lines do not change it. The bytes go
# to stdout with -p, and to a buffer without it (-b names it).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# await TARGET WANT FLAGS...: wait (at most 5 s) until the pending bytes of the
# pane are WANT; the pane has read its output by then.
await()
{
	t=$1
	want=$2
	shift 2
	n=0
	while :; do
		got=$($TMUX capture-pane -p -P "$@" -t "$t")
		[ "$got" = "$want" ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "$t $*: got '$got', want '$want'"
		sleep 0.1
	done
}

# Window 0: a partial CSI after some text. 1: a partial OSC. 2: nothing. 3: a
# partial OSC with a backslash and a control byte. 4: a partial DCS.
$TMUX new-session -d -x 80 -y 24 -s t "printf 'abc\\033[3'; sleep 100" || fail "new-session failed"
$TMUX new-window -d -t t:1 "printf 'x\\033]0;ti'; sleep 100" || fail "new-window failed"
$TMUX new-window -d -t t:2 "printf 'plain\\n'; sleep 100" || fail "new-window failed"
$TMUX new-window -d -t t:3 "printf 'a\\033]0;a\\\\\\\\b\\001'; sleep 100" || fail "new-window failed"
$TMUX new-window -d -t t:4 "printf '\\033P1;2'; sleep 100" || fail "new-window failed"

esc=$(printf '\033')
await t:0 "${esc}[3"
await t:1 "${esc}]0;ti"
await t:0 '\033[3' -C
await t:1 '\033]0;ti' -C
await t:3 '\033]0;a\134\134b\001' -C
await t:4 '\033P1;2' -C

# Nothing is pending: an empty line.
await t:2 ''
await t:2 '' -C
got=$($TMUX capture-pane -p -P -t t:2 | od -An -c | tr -d ' ')
[ "$got" = '\n' ] || fail "nothing pending: got '$got'"

# The flags for the lines do not change it.
for f in -J -N -e -a -M; do
	await t:0 "${esc}[3" $f
done
await t:0 "${esc}[3" -S 0 -E 3

# Without -p the bytes go to a buffer: the top buffer, or the one that -b names.
$TMUX capture-pane -P -t t:1 || fail "capture-pane -P failed"
got=$($TMUX show-buffer)
[ "$got" = "${esc}]0;ti" ] || fail "buffer: '$got'"
$TMUX capture-pane -P -b pending -t t:0 || fail "capture-pane -P -b failed"
got=$($TMUX show-buffer -b pending)
[ "$got" = "${esc}[3" ] || fail "named buffer: '$got'"
$TMUX capture-pane -P -b none -t t:2 || fail "capture-pane -P of nothing failed"
got=$($TMUX list-buffers -F '#{buffer_name}:#{buffer_size}' | tr '\n' ' ')
[ "$got" = 'pending:3 buffer0:6 ' ] || fail "buffers: '$got'"

exit 0
