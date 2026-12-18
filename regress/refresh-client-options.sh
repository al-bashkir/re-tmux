#!/bin/sh

# refresh-client: the pan flags (-c -L -R -U -D) with their adjustment and its
# errors, the flags -F and -f and the report -r that are set before the check
# for a control client, the error "not a control client" of -A -B -C, and for a
# control client the forms of -A and the errors of -C.
#
# The client of the pan and error parts is an inner tmux attached in a pane of
# an outer tmux; the outer pane is captured. The window of the inner tmux is
# 60x20 and the client 40x14, so the client views a part of the window. The
# cell of the window in row y and column x is the character at place
# (x + y) mod 62 of RULER, so the first two lines of the screen tell which part
# is on the screen.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"
OUT=$DIR/out
IN=$DIR/in
CONTENT=$DIR/content
PID=

cleanup()
{
	[ -n "$PID" ] && kill "$PID" 2>/dev/null
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$DIR"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

RULER=ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789

# Window of 20 lines of 60 cells; the last line has no newline.
y=0
: >"$CONTENT"
while [ $y -lt 20 ]; do
	printf '%s' "$RULER$RULER" | cut -c$((y + 1))-$((y + 60)) >>"$CONTENT"
	y=$((y + 1))
done
printf '%s' "$(cat "$CONTENT")" >"$CONTENT.1"

# shows S: wait (at most 5 s) until the first two lines of the screen start at
# place S of RULER (the window cell at place S is in the top left corner).
shows()
{
	l1=$(printf '%s' "$RULER$RULER" | cut -c$(($1 + 1))-$(($1 + 40)))
	l2=$(printf '%s' "$RULER$RULER" | cut -c$(($1 + 2))-$(($1 + 41)))
	n=0
	while :; do
		got=$($TMUX2 capture-pane -p -t outer | sed -n 1,2p | tr '\n' ' ')
		[ "$got" = "$l1 $l2 " ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "$2: screen starts '$got', want '$l1 $l2'"
		sleep 0.1
	done
}

# pan WHAT ARGS...: run refresh-client for the inner client.
pan()
{
	what=$1
	shift
	$TMUX refresh-client -t "$NAME" "$@" || fail "$what: refresh-client $* failed"
}

# error WHAT WANT ARGS...: the error of refresh-client for the inner client.
error()
{
	what=$1
	wanted=$2
	shift 2
	got=$($TMUX refresh-client -t "$NAME" "$@" 2>&1 >/dev/null) && fail "$what: no error"
	want "$what" "$got" "$wanted"
}

$TMUX new-session -d -s inner -x 60 -y 20 "cat '$CONTENT.1'; sleep 100" ||
	fail "inner new-session failed"
$TMUX set -g window-size manual || fail "set failed"
$TMUX set -g status off || fail "set failed"
$TMUX set -g automatic-rename off || fail "set failed"
$TMUX new-session -d -s second -x 60 -y 20 sleep 100 || fail "new-session failed"
$TMUX set -t second status off || fail "set failed"

$TMUX2 new-session -d -s outer -x 40 -y 14 'sleep 100' || fail "outer new-session failed"
$TMUX2 set -g status off || fail "set failed"
$TMUX2 set -g window-size manual || fail "set failed"
$TMUX2 set -g default-terminal screen || fail "set failed"
$TMUX2 respawn-pane -k -t outer "$TMUX attach-session -t inner" ||
	fail "respawn-pane failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "inner client did not attach"
	sleep 0.1
done
NAME=$($TMUX list-clients -F '#{client_name}') || fail "list-clients failed"

# Without a pan the view follows the cursor: the end of the last line.
shows 26 start

# -L and -U stop at 0.
pan left -L 100
shows 6 left
pan up -U 100
shows 0 up
pan right -R 3
shows 3 right
pan down -D 2
shows 5 down
pan left1 -L 1
shows 4 left1
pan up1 -U 1
shows 3 up1
# No adjustment is 1.
pan right1 -R
shows 4 right1
pan down1 -D
shows 5 down1
# -R and -D stop at the edge of the window.
pan rightmax -R 100
shows 22 rightmax
pan downmax -D 100
shows 26 downmax
# -c puts the view back to the cursor, also with an adjustment.
pan left -L 100
pan up -U 100
shows 0 up
pan clear -c
shows 26 clear
pan up -U 100
pan left -L 100
shows 0 left-again
pan clear2 -c 5
shows 26 clear2
# The first of the flags wins: L, R, U, D.
pan left -L 100
pan up -U 100
pan rd -R -D 4
shows 4 rd
pan ud -U -D 1
shows 4 ud
pan ld -L -R 1
shows 3 ld

# The pan belongs to the window: another current window is not panned.
pan up -U 100
pan left -L 100
shows 0 up-left
$TMUX new-window -d -t inner "cat '$CONTENT.1'; sleep 100" || fail "new-window failed"
$TMUX select-window -t inner:1 || fail "select-window failed"
shows 26 other-window
$TMUX select-window -t inner:0 || fail "select-window failed"
shows 26 first-window-again
pan wide -R 100
$TMUX kill-window -t inner:1 || fail "kill-window failed"

# The errors of the adjustment, for each of the flags (the adjustment is read
# before the flag is used, also for -c).
error word 'adjustment invalid' -L x
error zero 'adjustment too small' -U 0
error big 'adjustment too large' -R 2147483648
error negative 'adjustment too small' -D -- -1
error clear 'adjustment invalid' -c abc
shows 26 error

# The flags that come before the check for a control client: the client is not
# a control client, so -A -B -C give the error, and -F -f -r have done their work.
error control-A 'not a control client' -A '%0:on'
error control-B 'not a control client' -B 'name:%*:#{pane_id}'
error control-C 'not a control client' -C 80x24
flags()
{
	$TMUX list-clients -F '#{client_flags}'
}
error flag-f 'not a control client' -f ignore-size -A x
case $(flags) in *ignore-size*) ;; *) fail "-f ignore-size not set: $(flags)" ;; esac
pan clear-f -f '!ignore-size'
case $(flags) in *ignore-size*) fail "-f !ignore-size not cleared: $(flags)" ;; esac
error flag-F 'not a control client' -F ignore-size -B x
case $(flags) in *ignore-size*) ;; *) fail "-F ignore-size not set: $(flags)" ;; esac
error flag-Ff 'not a control client' -F '!ignore-size' -f read-only -C x
case $(flags) in *ignore-size*) fail "-F !ignore-size not cleared: $(flags)" ;; esac
case $(flags) in *read-only*) ;; *) fail "-f read-only not set: $(flags)" ;; esac
# A client that is read-only stays so (tmux 3.8 does not clear the flag).
pan clear-ro -f '!read-only'
case $(flags) in *read-only*) ;; *) fail "-f !read-only cleared the flag: $(flags)" ;; esac

# Reports that do nothing: no pane mark, no colon, no number, no such pane, not
# a colour reply.
for r in 'x' '%0' '%0:' '%x:foo' '%99999:foo' '%0:garbage' '%:foo' ''; do
	pan "report '$r'" -r "$r"
done
pan report-ok -r "$(printf '%%0:\033]11;rgb:ffff/ffff/ffff\033\\\\')"
# The state flags, -S and the redraw.
pan status -S
pan redraw
$TMUX has-session -t inner || fail "the inner server stopped"
shows 26 end

# A control client.
$TMUX2 kill-server 2>/dev/null || true
mkfifo "$IN"
: >"$OUT"
$TMUX -C attach-session -t second <"$IN" >"$OUT" 2>&1 &
PID=$!
exec 3>"$IN"

send() { printf '%s\n' "$*" >&3; }

# wait_for TEXT [SECONDS]
wait_for()
{
	i=0
	until grep -F -- "$1" "$OUT" >/dev/null 2>&1; do
		i=$((i + 1))
		[ $i -le $((${2:-5} * 10)) ] || fail "missing: $1: $(cat "$OUT")"
		sleep 0.1
	done
}

# nextseq: a new number (the callers can run in a subshell, so the count is in a file).
nextseq()
{
	k=$(($(cat "$DIR/seq" 2>/dev/null || echo 0) + 1))
	echo $k >"$DIR/seq"
	echo $k
}

# absent TEXT: the control client got all the output of the commands that it
# sent (a command that comes after another one, and a pause for the output).
absent()
{
	s=$(nextseq)
	send "display-message -p sync$s"
	wait_for "sync$s"
	sleep 0.3
	if grep -F -- "$1" "$OUT" >/dev/null 2>&1; then
		fail "unexpected: $1: $(cat "$OUT")"
	fi
}

# error_of ARGS...: the lines between %begin and %error of one command.
error_of()
{
	s=$(nextseq)
	send "display-message -p start$s"
	wait_for "start$s"
	send "$*"
	send "display-message -p end$s"
	wait_for "end$s"
	sed -n "/^start$s\$/,/^end$s\$/p" "$OUT" | grep -v "^%\|^start$s\$\|^end$s\$"
}

send 'display-message -p ready'
wait_for ready
pane=$($TMUX list-panes -t second -F '#{pane_id}')
[ -n "$pane" ] || fail "no pane"

want "size word" "$(error_of refresh-client -C bogus)" 'bad size argument'
want "size one" "$(error_of refresh-client -C 80)" 'bad size argument'
want "size small" "$(error_of refresh-client -C 0,0)" 'size too small or too big'
want "size small x" "$(error_of refresh-client -C 0x0)" 'size too small or too big'
want "size small y" "$(error_of refresh-client -C 80x0)" 'size too small or too big'
want "size big" "$(error_of refresh-client -C 100000,100000)" 'size too small or too big'
want "window small" "$(error_of refresh-client -C @0:0x1)" 'size too small or too big'
want "window big" "$(error_of refresh-client -C @0:100000x100000)" 'size too small or too big'
# Text after "@N:" that is no size is not an error: the size of the window is cleared.
want "window word" "$(error_of refresh-client -C @0:bogus)" ''
want "window none" "$(error_of refresh-client -C @x:80x24)" 'bad size argument'
want "size ok" "$(error_of refresh-client -C 100,40)" ''
want "size x ok" "$(error_of refresh-client -C 100x40)" ''
want "window ok" "$(error_of refresh-client -C @0:50x30)" ''
want "window clear" "$(error_of refresh-client -C @0:)" ''
want "status" "$(error_of refresh-client -S)" ''
want "redraw" "$(error_of refresh-client)" ''
want "adjustment" "$(error_of refresh-client -L x)" 'adjustment invalid'

# -A: a pane that is off gets no output until it is on again.
send "send-keys -t $pane -l OFFTEXT"
wait_for OFFTEXT
send "refresh-client -A '$pane:off'"
send "send-keys -t $pane -l HIDDEN"
absent HIDDEN
send "refresh-client -A '$pane:on'"
send "send-keys -t $pane -l SHOWN"
wait_for SHOWN
# A pane that is on is on: nothing changes. The forms that do nothing.
for a in "$pane:on" 'bogus' "$pane" "$pane:" '%x:on' '%99999:on' "$pane:bogus" ':on'; do
	want "-A $a" "$(error_of refresh-client -A "'$a'")" ''
done
send "send-keys -t $pane -l STILL"
wait_for STILL
# Several -A flags run in the order given.
send "refresh-client -A '$pane:off' -A '$pane:on'"
send "send-keys -t $pane -l ORDER"
wait_for ORDER
# pause and continue.
send "refresh-client -A '$pane:pause'"
wait_for "%pause $pane"
send "refresh-client -A '$pane:continue'"
wait_for "%continue $pane"

# -B: a subscription that is added and removed. A subscription that does not
# parse removes the one with the same text (none).
send "refresh-client -B 'sub:%*:#{pane_id}'"
wait_for "%subscription-changed sub"
want "-B bogus" "$(error_of refresh-client -B 'a:b:c:d')" ''

exit 0
