#!/bin/sh

# The signal state of the processes: a pane, a job (run-shell, if-shell, pipe-pane, popup) and the
# command that detach-client -E runs in the client start with no signal blocked, and with only the
# signals that tmux 3.8 leaves ignored. The server ignores QUIT, PIPE, TSTP, TTIN and TTOU. Only
# the bits of the signals that tmux sets are compared (INT, HUP, CHLD, CONT, TERM, USR1, USR2,
# WINCH, PIPE, TSTP, TTIN, TTOU, QUIT): the shell that starts the test can ignore others.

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

# wait_file FILE: wait (at most 10 s) until the child has written FILE.
wait_file()
{
	n=0
	while [ ! -s "$1" ]; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "no output in $1"
		sleep 0.1
	done
}

# The bits of the signals INT HUP CHLD CONT TERM USR1 USR2 WINCH PIPE TSTP TTIN TTOU QUIT.
MASK=$((0x83B5A07))

# state NAME: "ignored blocked" of the child NAME, as masked hexadecimal numbers.
state()
{
	wait_file "$DIR/$1"
	ign=$(sed -n 's/^SigIgn:[[:space:]]*//p' "$DIR/$1")
	blk=$(sed -n 's/^SigBlk:[[:space:]]*//p' "$DIR/$1")
	printf '%s: ign %x blk %x\n' "$1" $((0x$ign & MASK)) $((0x$blk & MASK))
}

PRINT="exec grep -E 'Sig(Ign|Blk)' /proc/self/status"

stop_server $TMUX2
stop_server $TMUX
$TMUX new-session -d -x80 -y24 'sleep 100' || fail "new-session failed"
pid=$($TMUX display-message -p '#{pid}')

$TMUX new-window -d "$PRINT >$DIR/pane" || fail "new-window failed"
$TMUX run-shell "$PRINT >$DIR/run" || fail "run-shell failed"
$TMUX if-shell "$PRINT >$DIR/if" 'display-message ok' || fail "if-shell failed"
$TMUX pipe-pane -t 0 "$PRINT >$DIR/pipe" || fail "pipe-pane failed"

# The popup and detach-client -E need a client: it runs in a pane of another server.
$TMUX2 new-session -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || fail "outer new-session failed"
n=0
while [ -z "$($TMUX list-clients -F '#{client_name}')" ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no client"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

# display-popup waits for the popup to close, so run it in the background.
$TMUX display-popup -c "$C" -E "$PRINT >$DIR/popup" &
wait_file "$DIR/popup"
$TMUX detach-client -t "$C" -E "$PRINT >$DIR/detach" || fail "detach-client failed"

cp /proc/$pid/status "$DIR/server"
{
	for name in pane run if pipe popup detach server; do
		state $name
	done
} >"$DIR/got"

# TTIN and TTOU (300000) stay ignored in every child: tmux 3.8 does not reset them. The server
# also ignores QUIT (4), PIPE (1000) and TSTP (80000).
cat >"$DIR/want" <<EOF
pane: ign 300000 blk 0
run: ign 300000 blk 0
if: ign 300000 blk 0
pipe: ign 300000 blk 0
popup: ign 300000 blk 0
detach: ign 300000 blk 0
server: ign 381004 blk 0
EOF
cmp -s "$DIR/want" "$DIR/got" || {
	diff "$DIR/want" "$DIR/got" >&2
	fail "the signal state is not the one of tmux 3.8"
}
exit 0
