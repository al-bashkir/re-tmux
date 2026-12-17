#!/bin/sh

# Where the error of a command goes, and what the message log (show-messages)
# keeps of it:
# - a client with no session (the command client): the text on its standard
#   error, exit status 1, and the log lines "NAME message: TEXT" and
#   "NAME command: COMMAND"; a client that is not UTF-8 gets the text with
#   "_" for each character that is not ASCII;
# - a control client: the text between %begin and %error, and the same log;
# - no client (a hook, or a file that a hook sources): "message: TEXT" with
#   "FILE:LINE: " before the text for a command of a file;
# - an attached client: the status line with the first letter in upper case,
#   and the log line "NAME message: TEXT" and "NAME key KEY: COMMAND" for a
#   key;
# - the commands after the one with the error, in its group (a line of a
#   file, a list with ";", a key binding), do not run, and the next group
#   does;
# - a command of a configuration file: the text with the file and the line in
#   the view mode of the first client.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL
# The client is UTF-8 when $TMUX or the locale says so: only LC_ALL does here.
unset TMUX LANG LC_CTYPE LC_MESSAGES

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="$TEST_TMUX -Ltest2 -f/dev/null"
TMUX3="$TEST_TMUX -Ltest3 -f$OUT/start.conf"
TMUX4="$TEST_TMUX -Ltest4 -f/dev/null"

fail()
{
	echo "$*" >&2
	for s in "$TMUX" "$TMUX2" "$TMUX3" "$TMUX4"; do
		$s kill-server 2>/dev/null || true
	done
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	for s in "$TMUX" "$TMUX2" "$TMUX3" "$TMUX4"; do
		$s kill-server 2>/dev/null || true
	done
	rm -rf "$OUT"
}
trap cleanup EXIT

# wait_for DESCRIPTION COMMAND...: run the command until it succeeds (at most
# 10 s).
wait_for()
{
	d=$1
	shift
	n=0
	until "$@" >/dev/null 2>&1; do
		n=$((n + 1))
		[ $n -lt 200 ] || fail "timeout: $d"
		sleep 0.05
	done
}

# msgs FIRST LAST: the lines FIRST to LAST of the message log of the server
# (the newest first, with no line of the command show-messages), without
# the time, with the number of a client, the name of the terminal of a client
# and the directory of the test replaced.
msgs()
{
	$TMUX show-messages | grep -v 'command: show-messages' |
		sed -n "$1,$2p" |
		sed -e 's/^[0-9:]*: //' \
			-e 's/client-[0-9][0-9]*/client-N/' \
			-e 's#/dev/pts/[0-9][0-9]*#PTS#' -e "s#$OUT#D#g"
}

# has_message TEXT: the message log has the text.
has_message()
{
	$TMUX show-messages | grep -qF "$1"
}

# check_msgs FIRST LAST WANT: compare the lines of the log with WANT.
check_msgs()
{
	got=$(msgs "$1" "$2")
	[ "$got" = "$3" ] || fail "message log $1-$2: got '$got', want '$3'"
}

$TMUX new-session -d -x 80 -y 24 -s t sleep 100 || fail "new-session failed"

# A client with no session: the error is on its standard error.
got=$($TMUX select-window -t nosuch4 2>&1 >/dev/null)
rc=$?
[ "$rc:$got" = "1:can't find window: nosuch4" ] ||
	fail "no session: got '$rc:$got'"
got=$($TMUX select-window -t nosuch4 2>/dev/null)
[ -z "$got" ] || fail "no session: output on the standard output: '$got'"
check_msgs 1 2 "client-N message: can't find window: nosuch4
client-N command: select-window -t nosuch4"
# The commands after the error, in the same list, do not run.
got=$($TMUX select-window -t nosuch5 \; display-message -p never5 2>&1)
[ "$?:$got" = "1:can't find window: nosuch5" ] || fail "list: got '$?:$got'"

# A client that is not UTF-8 gets "_" for each character that is not ASCII
# (here two characters of 2 and 3 bytes, an x and one of 4 bytes with width
# 2), and a UTF-8 client gets the bytes.
e=$(printf '\303\251\342\202\254x\360\237\230\200')
got=$(LC_ALL=C $TMUX select-window -t "$e" 2>&1)
[ "$got" = "can't find window: __x__" ] || fail "not UTF-8: '$got'"
got=$(LC_ALL=C $TMUX -u select-window -t "$e" 2>&1)
[ "$got" = "can't find window: $e" ] || fail "-u: '$got'"
got=$($TMUX select-window -t "$e" 2>&1)
[ "$got" = "can't find window: $e" ] || fail "UTF-8: '$got'"

# A line of a file (stdout and stderr apart): the commands of the list with
# the error do not run, the other lines run.
cat >"$OUT/group.conf" <<'EOF'
display-message -p a ; select-window -t nosuch ; display-message -p never1
display-message -p third
display-message -p fourth ; select-window -t nosuch2 ; display-message -p never2
display-message -p fifth
EOF
$TMUX source-file "$OUT/group.conf" >"$OUT/group.out" 2>"$OUT/group.err"
rc=$?
[ "$rc" = 1 ] || fail "source-file of the group file: exit status $rc"
got=$(cat "$OUT/group.out")
[ "$got" = "a
third
fourth
fifth" ] || fail "group output: '$got'"
got=$(cat "$OUT/group.err")
[ "$got" = "can't find window: nosuch
can't find window: nosuch2" ] || fail "group errors: '$got'"

# A control client. control_run TAG LOCALE COMMAND...: the commands of a
# control client with LC_ALL=LOCALE, then "display-message -p done", and the
# output of the client (the guard lines with no time and number) in
# $OUT/TAG.out.
control_run()
{
	tag=$1
	loc=$2
	shift 2
	mkfifo "$OUT/$tag.in" || fail "mkfifo failed"
	(env LC_ALL=$loc $TMUX -C attach -t t <"$OUT/$tag.in" \
		>"$OUT/$tag.raw" 2>&1) &
	pid=$!
	exec 7>"$OUT/$tag.in"
	for l in "$@" 'display-message -p done'; do
		printf '%s\n' "$l" >&7
	done
	wait_for "control client $tag" grep -q '^done$' "$OUT/$tag.raw"
	exec 7>&-
	wait $pid
	sed -e 's/^%\(begin\|end\|error\) [0-9]* [0-9]* /%\1 /' \
		"$OUT/$tag.raw" >"$OUT/$tag.out"
}
control_run ctl C.UTF-8 'select-window -t nosuch6' 'display-message -p hi' \
	'bogus-ctl' 'select-window -t nosuch6 ; display-message -p never7'
got=$(cat "$OUT/ctl.out")
want="%begin 0
%end 0
%session-changed \$0 t
%begin 1
can't find window: nosuch6
%error 1
%begin 1
hi
%end 1
%begin 1
parse error: unknown command: bogus-ctl
%error 1
%begin 1
can't find window: nosuch6
%error 1
%begin 1
done
%end 1
%exit"
# (the flags of the guard are 0 for attach-session and 1 for the others)
got=$(printf '%s\n' "$got" | sed 's/^%\(begin\|end\|error\) \([01]\) *$/%\1 \2/')
[ "$got" = "$want" ] || fail "control client: got '$got', want '$want'"
check_msgs 1 6 "client-N command: display-message -p done
client-N message: can't find window: nosuch6
client-N command: select-window -t nosuch6
client-N command: display-message -p hi
client-N message: can't find window: nosuch6
client-N command: select-window -t nosuch6"

# The text of a control client that is not UTF-8.
control_run ctl2 C 'select-window -t '"$e"
got=$(grep -F 'find window' "$OUT/ctl2.out")
[ "$got" = "can't find window: __x__" ] || fail "control, not UTF-8: '$got'"
control_run ctl3 C.UTF-8 'select-window -t '"$e"
got=$(grep -F 'find window' "$OUT/ctl3.out")
[ "$got" = "can't find window: $e" ] || fail "control, UTF-8: '$got'"

# No client: a hook. The error is only in the log.
$TMUX set-hook -g window-linked 'select-window -t nosuch3' ||
	fail "set-hook failed"
$TMUX new-window -d -t t:5 sleep 100 || fail "new-window failed"
wait_for "the hook" has_message "message: can't find window: nosuch3"
check_msgs 1 2 "message: can't find window: nosuch3
command: select-window -t nosuch3"
$TMUX set-hook -gu window-linked || fail "set-hook -u failed"

# No client: a hook that sources a file. The lines of the file are groups:
# the error has the file and the line.
cat >"$OUT/hook.conf" <<'EOF'
set-option -g @a 1
select-window -t nosuch1 ; set-option -g @never 1
set-option -g @c 3
EOF
$TMUX set-hook -g window-linked "source-file $OUT/hook.conf" ||
	fail "set-hook failed"
$TMUX new-window -d -t t:6 sleep 100 || fail "new-window failed"
wait_for "the file" has_message "command: set-option -g @c 3"
check_msgs 1 5 "command: set-option -g @c 3
message: D/hook.conf:2: can't find window: nosuch1
command: select-window -t nosuch1
command: set-option -g @a 1
command: source-file D/hook.conf"
$TMUX set-hook -gu window-linked || fail "set-hook -u failed"
got="$($TMUX show-options -gqv @a)$($TMUX show-options -gqv @c)$($TMUX show-options -gqv @never)"
[ "$got" = 13 ] || fail "the options of the file: '$got'"

# A configuration file: the causes of the errors in the view mode of the
# first client, and the commands after an error in the next lines run.
cat >"$OUT/start.conf" <<'EOF'
set -g @a 1
select-window -t nosuch
set -g @b 2
select-window -t nosuch1 ; display-message -p never
set -g @c 3
EOF
$TMUX3 new-session -d -x 80 -y 24 -s t sleep 100 || fail "new-session failed"
got=$($TMUX3 show-options -gqv @a)$($TMUX3 show-options -gqv @b)$($TMUX3 show-options -gqv @c)
[ "$got" = 123 ] || fail "the options of the configuration file: '$got'"
$TMUX2 new-session -d -x 80 -y 24 -s a \
	"env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX3 -u attach -t t" ||
	fail "new-session of the outer server failed"
wait_for "the causes" sh -c "$TMUX2 capture-pane -p -t a | grep -q 'start.conf:4: no current target'"
# (the first line has the position [1/1] over its end when the path is long)
got=$($TMUX2 capture-pane -p -t a | grep 'start.conf' |
	sed -e "s#$OUT#D#" -e 's/ *\[1\/1\]$//' -e 's/\(no current targe\).*/\1/')
[ "$got" = "D/start.conf:2: no current targe
D/start.conf:4: no current targe" ] || fail "the causes: '$got'"
got=$($TMUX3 display-message -p '#{pane_mode}')
[ "$got" = view-mode ] || fail "the pane of the causes: '$got'"
$TMUX3 kill-server || fail "kill-server failed"

# An attached client: the status line and the log. The key F6 has a list of
# commands, of which the second one fails, so the third does not run.
$TMUX4 new-session -d -x 80 -y 24 -s t sleep 100 || fail "new-session failed"
$TMUX4 set -g display-time 0 || fail "set display-time failed"
$TMUX4 bind -n F5 select-window -t nosuch7 || fail "bind F5 failed"
$TMUX4 bind -n F6 'display-message -p ok8 ; select-window -t nosuch8 ; display-message -p never8' || fail "bind F6 failed"
$TMUX2 kill-server 2>/dev/null
n=0
while $TMUX2 has-session 2>/dev/null; do
	n=$((n + 1))
	[ $n -lt 200 ] || fail "the outer server did not exit"
	sleep 0.05
done
$TMUX2 new-session -d -x 80 -y 24 -s b \
	"env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX4 -u attach -t t" ||
	fail "new-session of the outer server failed"
wait_for "the client" sh -c "$TMUX4 list-clients -F '#{client_name}' | grep -q pts"
$TMUX2 send-keys -t b F5 || fail "send-keys failed"
wait_for "the status line" sh -c "$TMUX2 capture-pane -p -t b | grep -q \"^Can't find window: nosuch7\""
got=$($TMUX4 show-messages | grep -v 'command: show-messages' | sed -n 1,2p |
	sed -e 's/^[0-9:]*: //' -e 's#/dev/pts/[0-9]*#PTS#')
[ "$got" = "PTS message: Can't find window: nosuch7
PTS key F5: select-window -t nosuch7" ] || fail "the log of F5: '$got'"
$TMUX2 send-keys -t b F6 || fail "send-keys failed"
wait_for "the status line of F6" sh -c "$TMUX2 capture-pane -p -t b | grep -q \"^Can't find window: nosuch8\""
got=$($TMUX4 show-messages | grep -v 'command: show-messages' | sed -n 1,3p |
	sed -e 's/^[0-9:]*: //' -e 's#/dev/pts/[0-9]*#PTS#')
[ "$got" = "PTS message: Can't find window: nosuch8
PTS key F6: select-window -t nosuch8
PTS key F6: display-message -p ok8" ] || fail "the log of F6: '$got'"
$TMUX4 show-messages | grep -qF 'key F6: display-message -p never8' &&
	fail "never8 ran"

exit 0
