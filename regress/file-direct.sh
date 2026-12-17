#!/bin/sh

# A command that has no client with a terminal to send to reads and writes its
# files in the server: a configuration file (no client) and a key binding (an
# attached client). save-buffer and load-buffer write and read the file
# (-a appends), and the error of a file that cannot be opened is the errno
# text. - is the standard output or input of the client, so there is none:
# "Bad file descriptor".

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f$OUT/conf"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	$TMUX2 kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	$TMUX2 kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# The configuration file runs with no client.
cat >"$OUT/conf" <<EOF
set-buffer -b a hello
save-buffer -b a $OUT/w
save-buffer -a -b a $OUT/w
load-buffer -b l $OUT/w
bind -n F5 save-buffer -b a /nonexistent/dir/x
bind -n F6 save-buffer -b a -
bind -n F7 load-buffer -b m -
bind -n F8 load-buffer -b m /nonexistent/dir/x
bind -n F9 save-buffer -a -b a $OUT/w2
EOF

$TMUX new-session -d -s s -x 60 -y 10 || fail "new-session failed"
want "file written" "$(cat "$OUT/w")" "hellohello"
want "file read" "$($TMUX show-buffer -b l)" "hellohello"

# last WANT: wait until the last line of the screen of the attached client is WANT.
last()
{
	i=0
	while [ $i -lt 100 ]; do
		line=$($TMUX2 capture-pane -p | tail -1 | sed 's/ *$//')
		[ "$line" = "$1" ] && return 0
		i=$((i + 1))
		sleep 0.1
	done
	fail "the last line is '$line', want '$1'"
}

# The keys come from the terminal of a client that is attached.
$TMUX set -g display-time 5000 || fail "set failed"
$TMUX2 new-session -d -s o -x 60 -y 10 "env TERM=xterm-256color $TEST_TMUX -Ltest attach" ||
	fail "outer new-session failed"
i=0
while [ $i -lt 100 ]; do
	[ "$($TMUX list-clients | wc -l | tr -d ' ')" = 1 ] && break
	i=$((i + 1))
	sleep 0.1
done
[ "$($TMUX list-clients | wc -l | tr -d ' ')" = 1 ] || fail "the client did not attach"

# F5 to F9 as the terminal sends them.
$TMUX2 send-keys -H 1b 5b 31 35 7e || fail "send-keys failed"
last "No such file or directory: /nonexistent/dir/x"
$TMUX2 send-keys -H 1b 5b 31 37 7e || fail "send-keys failed"
last "Bad file descriptor: -"
$TMUX display-message mark || fail "display-message failed"
last "mark"
$TMUX2 send-keys -H 1b 5b 31 38 7e || fail "send-keys failed"
last "Bad file descriptor: -"
$TMUX2 send-keys -H 1b 5b 31 39 7e || fail "send-keys failed"
last "No such file or directory: /nonexistent/dir/x"
$TMUX2 send-keys -H 1b 5b 32 30 7e || fail "send-keys failed"
i=0
while [ $i -lt 100 ] && [ "$(cat "$OUT/w2" 2>/dev/null)" != "hello" ]; do
	i=$((i + 1))
	sleep 0.1
done
want "file written for a client" "$(cat "$OUT/w2")" "hello"

exit 0
