#!/bin/sh

# The jobs of #() in the status line: the same command in two parts of one
# format is one job (the same output) and a window list makes a job for each
# window; the status line is drawn again when a job ends, with no other
# trigger; a new command runs again; a job that takes more than a second to
# give output shows <'command' not ready> and then the output, and the last
# output stays while the job runs again.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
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

$TMUX new-session -d -s a -x 60 -y 5 -n w1 cat || fail "new-session failed"
$TMUX new-window -d -t a: -n w2 cat || fail "new-window w2 failed"
$TMUX new-window -d -t a: -n w3 cat || fail "new-window w3 failed"
# The status line is drawn again only when a job ends (and when a command or an
# option asks for it).
$TMUX set -g status-interval 0 || fail "set status-interval failed"
$TMUX set -g status-left-length 40 || fail "set status-left-length failed"
$TMUX set -g status-right-length 40 || fail "set status-right-length failed"
$TMUX set -g window-status-current-format '#W:#(date +%N)' || fail "set window-status-current-format failed"
$TMUX set -g window-status-format '#W:#(date +%N)' || fail "set window-status-format failed"
$TMUX set -g status-left 'L#(date +%N) ' || fail "set status-left failed"
$TMUX set -g status-right ' R#(date +%N)' || fail "set status-right failed"
$TMUX2 new-session -d -s o -x 60 -y 5 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set status failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

# row: the status line (the last row of the outer pane), with no space at the
# end.
row() { $TMUX2 capture-pane -p -t o | sed -n '5p' | sed 's/ *$//'; }

# The jobs run once for the first drawing and give nothing; when they end the
# line is drawn with their output. Wait (at most 5 s) until the line has the
# nine digits of the nanoseconds in the five places: two of the same command,
# and one for each window. The same command in the left and the right part is
# one job (the same digits); the windows have a job each (other digits).
check()
{
	n=0
	while :; do
		if row | grep -Eq '^L[0-9]{9} w1:[0-9]{9} w2:[0-9]{9} w3:[0-9]{9} R[0-9]{9}$'; then
			break
		fi
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the status line is '$(row)'"
		sleep 0.1
	done
	line=$(row)
	left=${line#L}
	left=${left%% *}
	right=${line##* R}
	[ "$left" = "$right" ] || fail "$1: the left and the right part are not one job: '$line'"
	w1=${line#* w1:}
	w1=${w1%% *}
	w2=${line#* w2:}
	w2=${w2%% *}
	w3=${line#* w3:}
	w3=${w3%% *}
	[ "$w1" != "$w2" ] && [ "$w2" != "$w3" ] && [ "$w1" != "$w3" ] ||
		fail "$1: the windows share a job: '$line'"
}
check "first drawing"
$TMUX refresh-client -S || fail "refresh-client failed"
check "after a refresh"

# A job that ends draws the status line again with no other trigger (the
# interval is 0).
$TMUX set -g window-status-current-format '' || fail "set window-status-current-format failed"
$TMUX set -g window-status-format '' || fail "set window-status-format failed"
$TMUX set -g status-left '' || fail "set status-left failed"
$TMUX set -g status-right '#(sleep 1; echo DONE)' || fail "set status-right failed"
n=0
while ! row | grep -q 'DONE$'; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no DONE when the job ended: '$(row)'"
	sleep 0.1
done

# A new command is a new job.
$TMUX set -g status-right '#(echo NEW)' || fail "set status-right failed"
n=0
while ! row | grep -q 'NEW$'; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no NEW for a new command: '$(row)'"
	sleep 0.1
done

# A job that needs 5 seconds: when the status line is drawn two seconds after
# the start (the interval is 1 s) it has the text, and later the output. The
# output stays when the job runs again.
$TMUX set -g status-interval 1 || fail "set status-interval failed"
$TMUX set -g status-right '#(sleep 5; echo SLOW)' || fail "set status-right failed"
# text: the status line with no space at the start (the right part is at the
# end of the line).
text() { row | sed 's/^ *//'; }
n=0
while [ "$(text)" != "<'sleep 5; echo SLOW' not ready>" ]; do
	n=$((n + 1))
	[ $n -le 40 ] || fail "no 'not ready' text: '$(text)'"
	sleep 0.1
done
n=0
while [ "$(text)" != "SLOW" ]; do
	n=$((n + 1))
	[ $n -le 80 ] || fail "no output of the slow job: '$(text)'"
	sleep 0.1
done
# The next drawings start the job again; the output is still shown.
sleep 2.5
[ "$(text)" = "SLOW" ] || fail "the output did not stay: '$(text)'"

exit 0
