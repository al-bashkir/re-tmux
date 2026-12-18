#!/bin/sh

# With synchronize-panes on, the keys that send-keys sends to one pane go to
# every pane of the window. A paste (paste-buffer) goes to the target pane
# only. With the option off again, the keys go to the target pane only.
# The panes run cat, so the terminal echo shows what each pane has read.
# The expected screens are the ones of tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestSPI$$ -f/dev/null"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null
	exit 1
}

# last PANE: the last line of PANE that is not empty.
last()
{
	$TMUX capture-pane -p -t "$1" | grep -v '^$' | tail -1
}

# want PANE TEXT: wait until the last line of PANE is TEXT.
want()
{
	i=0
	while [ $i -lt 100 ]; do
		[ "$(last "$1")" = "$2" ] && return 0
		i=$((i + 1))
		sleep 0.1
	done
	fail "pane $1: last line '$(last "$1")', expected '$2'"
}

$TMUX new-session -d -x 80 -y 24 'cat' || exit 1
$TMUX split-window -d 'cat' || fail "split-window failed"
$TMUX setw synchronize-panes on || fail "setw synchronize-panes failed"

# send-keys to pane 0 reaches both panes: the echo and the output of cat.
$TMUX send-keys -t 0 'hello' Enter
i=0
while [ $i -lt 100 ]; do
	n0=$($TMUX capture-pane -p -t 0 | grep -c '^hello$')
	n1=$($TMUX capture-pane -p -t 1 | grep -c '^hello$')
	[ "$n0" = 2 ] && [ "$n1" = 2 ] && break
	i=$((i + 1))
	sleep 0.1
done
[ "$n0" = 2 ] && [ "$n1" = 2 ] || fail "hello lines: pane 0 $n0, pane 1 $n1, expected 2 and 2"

# paste-buffer to pane 0 stays in pane 0. The key that follows goes to both
# panes, and the server writes to both in order, so pane 1 has read the paste
# if it had got it.
$TMUX set-buffer 'pasted' || fail "set-buffer failed"
$TMUX paste-buffer -t 0 || fail "paste-buffer failed"
$TMUX send-keys -t 0 'x'
want 0 'pastedx'
want 1 'x'

# With the option off, the keys go to pane 0 only.
$TMUX setw synchronize-panes off || fail "setw synchronize-panes off failed"
$TMUX send-keys -t 0 'y'
want 0 'pastedxy'
$TMUX send-keys -t 1 'z'
want 1 'xz'

$TMUX kill-server 2>/dev/null
exit 0
