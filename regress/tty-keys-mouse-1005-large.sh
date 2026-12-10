#!/bin/sh

# A mouse click that the terminal reports in SGR form (CSI < b ; x ; y M) reaches a pane with mouse
# mode 1005 (UTF-8 coordinates) as ESC [ M, the button byte, and the column and the row, each
# plus 33, as a UTF-8 character. The column 95 is the last that is a single byte (0x7f). Columns
# above it are two bytes: 96 is 0xc2 0x80, 195 is 0xc3 0xa3. The press is at the row 5 (byte
# 0x25) and has button byte 0x20, the release has 0x23.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
DIR=$(mktemp -d) || exit 1

cleanup()
{
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

stop_server $TMUX2
stop_server $TMUX
# The pane asks for the mouse and writes what it reads to a file.
$TMUX new-session -d -x200 -y10 -s main \
	"stty raw -echo; printf '\\033[?1000h\\033[?1005h'; exec cat >$DIR/out" || fail "new-session failed"
$TMUX set -g status off || fail "set failed"
$TMUX2 new-session -d -x200 -y10 "env TERM=xterm-256color $TMUX -u attach" || fail "outer new-session failed"

# The client turns the mouse on in its terminal: the outer pane has a mouse mode.
n=0
until [ "$($TMUX2 display-message -p -t 0 '#{mouse_any_flag}')" = 1 ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "the client did not turn the mouse on"
	sleep 0.1
done

for x in 50 95 96 100 150 195; do
	$TMUX2 send-keys -t 0 -l "$(printf '\033[<0;%d;5M\033[<0;%d;5m' $x $x)" || fail "send-keys failed"
done

# Columns 50, 95, 96, 100, 150 and 195, press and release.
printf '\033[M \122\045\033[M#\122\045' >"$DIR/want"
printf '\033[M \177\045\033[M#\177\045' >>"$DIR/want"
printf '\033[M \302\200\045\033[M#\302\200\045' >>"$DIR/want"
printf '\033[M \302\204\045\033[M#\302\204\045' >>"$DIR/want"
printf '\033[M \302\266\045\033[M#\302\266\045' >>"$DIR/want"
printf '\033[M \303\243\045\033[M#\303\243\045' >>"$DIR/want"
size=$(wc -c <"$DIR/want")
n=0
while [ "$(wc -c <"$DIR/out" 2>/dev/null || echo 0)" -lt "$size" ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "the pane got only $(wc -c <"$DIR/out") of $size bytes"
	sleep 0.1
done
cmp -s "$DIR/want" "$DIR/out" || fail "the pane got '$(od -An -c "$DIR/out")'"
exit 0
