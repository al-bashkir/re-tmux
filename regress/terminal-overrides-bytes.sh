#!/bin/sh

# The values and the patterns of terminal-overrides and terminal-features keep
# bytes that are not valid UTF-8, as tmux 3.8 does: a value with the byte \351
# reaches the capability as it is (not as U+FFFD), and a pattern with the byte
# matches a terminal whose name has the byte. The second part needs a terminfo
# entry with such a name: it is skipped (and the script passes) if tic cannot
# make one.

PATH=/bin:/usr/bin:$PATH
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

bad=$(printf '\351')

# attach TERM: a client of the inner server in a pane of the outer server.
attach()
{
	$TMUX2 new-window -d -n w "env TERM='$1' TERMINFO=$OUT/ti $TMUX attach-session -t s" ||
		fail "outer window failed"
	n=0
	until [ "$($TMUX list-clients -F x 2>/dev/null)" = x ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "the client did not attach"
		sleep 0.1
	done
}

# detach: wait until the inner server has no client.
detach()
{
	$TMUX detach-client -s s 2>/dev/null
	n=0
	until [ -z "$($TMUX list-clients -F x 2>/dev/null)" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "the client did not detach"
		sleep 0.1
	done
	$TMUX2 kill-window -t w 2>/dev/null
}

$TMUX new-session -d -s s -x 80 -y 24 'exec sleep 100' || fail "new-session failed"
$TMUX2 new-session -d -s o -x 80 -y 24 'exec sleep 100' || fail "outer new-session failed"

# The value of an override.
$TMUX set -as terminal-overrides "screen*:Ss=Q${bad}x" || fail "set Ss"
$TMUX set -as terminal-overrides "screen*:Se=${bad}" || fail "set Se"
attach screen
msgs=$($TMUX show-messages -T) || fail "show-messages failed"
echo "$msgs" | grep -aF 'Ss: (string) Q\351x' >/dev/null ||
	fail "Ss is not Q\\351x: $(echo "$msgs" | grep -a ' Ss:' | od -c | head -4)"
echo "$msgs" | grep -aF 'Se: (string) \351' >/dev/null ||
	fail "Se is not \\351: $(echo "$msgs" | grep -a ' Se:' | od -c | head -4)"
detach

# The patterns, with a terminal name that has the byte.
mkdir "$OUT/ti" || exit 1
printf 'fbt%s|terminal with a name that is not UTF-8,\n\tam, cols#80, lines#24, clear=\\E[H\\E[J, cup=\\E[%%i%%p1%%d;%%p2%%dH,\n' \
	"$bad" >"$OUT/name.src"
if ! tic -x -o "$OUT/ti" "$OUT/name.src" >"$OUT/tic.log" 2>&1 ||
	[ -z "$(find "$OUT/ti" -type f)" ]; then
	echo "skipped the pattern part: tic cannot make an entry with a name that is not UTF-8"
	exit 0
fi

$TMUX set -as terminal-features "fbt[${bad}]:sixel" || fail "set terminal-features"
$TMUX set -as terminal-overrides "fbt[${bad}]:Ss=ZZ" || fail "set terminal-overrides"
attach "fbt${bad}"
[ "$($TMUX list-clients -F '#{client_termname}' | od -An -c)" = "$(printf 'fbt\351\n' | od -An -c)" ] ||
	fail "the client has another terminal name: $($TMUX list-clients -F '#{client_termname}' | od -c | head -3)"
case $($TMUX list-clients -F '#{client_termfeatures}') in
*sixel*) ;;
*) fail "the pattern of terminal-features did not match: $($TMUX list-clients -F '#{client_termfeatures}')" ;;
esac
$TMUX show-messages -T | grep -aF 'Ss: (string) ZZ' >/dev/null ||
	fail "the pattern of terminal-overrides did not match: $($TMUX show-messages -T | grep -a ' Ss:')"
detach

stop_server $TMUX || fail "the server does not stop"
exit 0
