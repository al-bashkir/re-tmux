#!/bin/sh

# A terminal that does not report its theme (CSI ? 997) but answers the
# background colour query (OSC 11) gets the theme that the colour has
# (tmux 415885ecb9): the theme colours come from light-theme-* for a light
# background and dark-theme-* for a dark one. The client runs on a pty from
# socat, which gives no reply of its own; the reply is written to the pty.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

DIR=$(mktemp -d) || exit 1
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; rm -rf "$DIR"; exit 1; }
# A client with 256 colours; $1 is the name of the output file, the rest is
# written to the pty after one second.
client() {
	out=$1
	shift
	(
		sleep 1
		printf "$1"
		sleep 3
	) | socat - "EXEC:env TERM=xterm $TEST_TMUX -f/dev/null -Ltest -T 256 attach,pty,setsid,ctty,rawer" >"$DIR/$out" 2>&1 &
	sleep 2
	# The new colours are used by the next redraw.
	$TMUX refresh-client
	sleep 1
}
# The last part of the output with the escape character shown as @.
tail_of() { tr '\033' '@' <"$DIR/$1" | tail -c 400; }

command -v socat >/dev/null || { echo "socat is needed"; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -s dark-theme-green colour100 || exit 1
$TMUX set -s light-theme-green colour200 || exit 1
$TMUX set -s theme detect || exit 1
$TMUX set -g status-interval 1 || exit 1

client light '\033]11;rgb:ffff/ffff/ffff\007'
tail_of light | grep -q '48;5;200' || fail "light: $(tail_of light)"
$TMUX detach-client 2>/dev/null
sleep 1

client dark '\033]11;rgb:0000/0000/0000\007'
tail_of dark | grep -q '48;5;100' || fail "dark: $(tail_of dark)"
if tail_of dark | grep -q '48;5;200'; then fail "dark has the light colour: $(tail_of dark)"; fi

$TMUX kill-server 2>/dev/null
rm -rf "$DIR"
exit 0
