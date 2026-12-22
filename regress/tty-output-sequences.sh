#!/bin/sh

# Fails on tmux 3.8 on purpose: it batches the output of a pane, so ED1 redraws the whole line.

# The bytes that the client writes to its terminal when the pane gets ED1 (erase above, CSI 1 J),
# ICH (insert characters, CSI @), SD (scroll down, CSI T) and DECALN (the E screen, ESC # 8). The
# pane is a "cat" of a fifo, so the test controls the bytes. The terminal is a pane of a second
# server (xterm-256color); its pipe-pane has the raw stream. The output of each sequence is looked
# for in the stream, in this order, as hexadecimal text.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
DIR=$(mktemp -d) || exit 1
mkfifo "$DIR/fifo" || exit 1

cleanup()
{
	exec 3>&-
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

# hex FORMAT: the bytes that printf makes from FORMAT, as hexadecimal text.
hex()
{
	printf "$1" | od -An -v -tx1 | tr -d ' \n'
}

# OFF is the number of hexadecimal digits of the stream that earlier steps have used.
OFF=0

# step NAME INPUT OUTPUT: the pane gets INPUT, and the stream has OUTPUT after the part that
# earlier steps found (at most 10 s of waiting).
step()
{
	want=$(hex "$3")
	printf "$2" >&3
	n=0
	while :; do
		rest=$(od -An -v -tx1 "$DIR/log" | tr -d ' \n' | cut -c$((OFF + 1))-)
		case $rest in
		*"$want"*) break ;;
		esac
		n=$((n + 1))
		[ $n -gt 100 ] && fail "$1: no $want in the stream, it has: $rest"
		sleep 0.1
	done
	before=${rest%%"$want"*}
	OFF=$((OFF + ${#before} + ${#want}))
}

stop_server $TMUX2
stop_server $TMUX
$TMUX new-session -d -x20 -y6 -s main "cat $DIR/fifo" || fail "new-session failed"
$TMUX set -g status off || fail "set failed"
exec 3<>"$DIR/fifo"
printf 'AAAAAAAAAAAAAAAAAAAA\r\nBBBBBBBBBBBBBBBBBBBB\r\nCCCCCCCCCCCCCCCCCCCC\r\nDDDDDDDDDDDDDDDDDDDD\r\nEEEEEEEEEEEEEEEEEEEE\r\nFFFFFFFFFFFFFFFFFFFF' >&3

$TMUX2 new-session -d -x20 -y6 "env TERM=xterm-256color $TMUX -u attach" || fail "outer new-session failed"
$TMUX2 pipe-pane -t 0 -o "cat >>$DIR/log" || fail "pipe-pane failed"
n=0
until $TMUX2 capture-pane -p -t 0 | grep -q '^FFFFFFFFFFFFFFFFFFFF$'; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "the client did not draw the pane"
	sleep 0.1
done
# The first draw can be late in the log: look from here.
OFF=$(od -An -v -tx1 "$DIR/log" | tr -d ' \n' | wc -c)

E20=EEEEEEEEEEEEEEEEEEEE
step ed1 '\033[3;8H\033[1J' \
	'\033[?2026h\033[1;1H\033[K\r\n\033[K\r\n        CCCCCCCCCCCC\033[3;8H\033[?12l\033[?25h\033[?2026l'
step ich '\033[2;5H\033[3@' \
	'\033[?2026h\033[?25l\033[2;1H\033[K\033[4C\033[?12l\033[?25h\033[?2026l'
step sd '\033[2T' \
	'\033[?2026h\033[?25l\033[H\033[K\r\n\033[K\r\n\033[K\r\n\033[K\r\n        CCCCCCCCCCCC\033[6;1HDDDDDDDDDDDDDDDDDDDD\033[2;5H\033[?12l\033[?25h\033[?2026l'
step decaln '\033#8' \
	"\\033[?2026h\\033[?25l\\033[H$E20\\033[2;1H$E20\\033[3;1H$E20\\033[4;1H$E20\\033[5;1H$E20\\033[6;1H$E20\\033[1;1H\\033[?12l\\033[?25h\\033[?2026l"
exit 0
