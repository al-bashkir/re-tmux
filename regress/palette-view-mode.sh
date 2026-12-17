#!/bin/sh

# The view mode of a pane (the output of run-shell) has no palette: OSC 4 in the
# text does not change the colours. A cell with the colour 200 of the 256 colour
# palette, after OSC 4 sets the entry 200 to red, is drawn with the colour 200.
# The outer server shows what the client of the inner server wrote. The override
# of clear makes tmux take the terminal for one that is not a VT100: the client
# of the inner server does not ask the outer terminal what it can do.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -LtestI$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestO$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
}
trap cleanup 0 1 15

stop_server $OUTER
stop_server $INNER

$INNER new-session -d -s inner -x20 -y3 "exec sleep 100" ||
	fail "new-session failed"
$INNER set-option -g status off || fail "set-option failed"
$INNER set-option -s terminal-overrides 'xterm-256color:clear=\Ec' ||
	fail "set-option terminal-overrides failed"

$OUTER new-session -d -s outer -x20 -y3 \
	"env TERM=xterm-256color $INNER -u attach-session -t inner" ||
	fail "outer new-session failed"
$OUTER set-option -g status off || fail "outer set-option failed"
sleep 1

$INNER run-shell -t inner:0 \
	"printf '\\033]4;200;rgb:ff/00/00\\033\\\\\\033[38;5;200mX\\033[0m\\n'" ||
	fail "run-shell failed"
[ "$($INNER display-message -p -t inner:0 '#{pane_in_mode}')" = 1 ] ||
	fail "the pane is not in a mode"

want=$(printf '\033[38;5;200mX' | od -An -c | tr -d ' \n')
i=0
while [ "$i" -lt 50 ]; do
	got=$($OUTER capture-pane -p -e -t outer | sed -n 1p | od -An -c | tr -d ' \n')
	case "$got" in
	"$want"*) exit 0 ;;
	esac
	sleep 0.1
	i=$((i + 1))
done
fail "the first line is '$got', not '$want'"
