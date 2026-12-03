#!/bin/sh

# The layout formats pick the layout string for the client the text is sent to,
# which is the client that runs the command, not the -c target of the format:
# a control client that has not asked for the new layouts gets the old string
# even when it names a client that has, and the other way round.

PATH=/bin:/usr/bin
TERM=screen
LANG=C.UTF-8
LC_ALL=C.UTF-8
export TERM LANG LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
$TMUX kill-server 2>/dev/null

DIR=$(mktemp -d) || exit 1
OLDIN="$DIR/old-in"
OLDOUT="$DIR/old-out"
NEWIN="$DIR/new-in"
NEWOUT="$DIR/new-out"
OLDPID=
NEWPID=

cleanup()
{
	exec 4>&- 5>&-
	[ -n "$OLDPID" ] && kill "$OLDPID" 2>/dev/null
	[ -n "$NEWPID" ] && kill "$NEWPID" 2>/dev/null
	$TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# wait_for $file $text
wait_for()
{
	i=0
	while [ "$i" -lt 50 ]; do
		grep -F -- "$2" "$1" >/dev/null 2>&1 && return 0
		sleep 0.1
		i=$((i + 1))
	done
	echo "missing from $1: $2" >&2
	cat "$1" >&2
	return 1
}

$TMUX new-session -d -s L -x 80 -y 24 || exit 1
$TMUX split-window -d -h -t L: || exit 1

mkfifo "$OLDIN" "$NEWIN" || exit 1
: >"$OLDOUT"
: >"$NEWOUT"
$TMUX -C attach -t L <"$OLDIN" >"$OLDOUT" 2>&1 &
OLDPID=$!
exec 4>"$OLDIN"
$TMUX -C attach -f new-layouts -t L <"$NEWIN" >"$NEWOUT" 2>&1 &
NEWPID=$!
exec 5>"$NEWIN"

printf 'display-message -p "OLDNAME #{client_name}"\n' >&4
printf 'display-message -p "NEWNAME #{client_name}"\n' >&5
wait_for "$OLDOUT" OLDNAME || fail "old client did not start"
wait_for "$NEWOUT" NEWNAME || fail "new client did not start"
oldname=$(sed -n 's/^OLDNAME //p' "$OLDOUT")
newname=$(sed -n 's/^NEWNAME //p' "$NEWOUT")
[ -n "$oldname" ] && [ -n "$newname" ] && [ "$oldname" != "$newname" ] ||
	fail "client names '$oldname' '$newname'"

# The client that has not asked for new layouts names the one that has: it still
# gets the old layout. The same format is given to a client that did.
printf 'display-message -p -c %s "OLDASKS #{window_layout}"\n' "$newname" >&4
printf 'display-message -p -c %s "OLDASKS-VISIBLE #{window_visible_layout}"\n' "$newname" >&4
printf 'display-message -p -c %s "NEWASKS #{window_layout}"\n' "$oldname" >&5
printf 'display-message -p -c %s "NEWASKS-VISIBLE #{window_visible_layout}"\n' "$oldname" >&5
wait_for "$OLDOUT" OLDASKS-VISIBLE || fail "no answer for the old client"
wait_for "$NEWOUT" NEWASKS-VISIBLE || fail "no answer for the new client"

old=$(sed -n 's/^OLDASKS //p' "$OLDOUT")
oldvisible=$(sed -n 's/^OLDASKS-VISIBLE //p' "$OLDOUT")
new=$(sed -n 's/^NEWASKS //p' "$NEWOUT")
newvisible=$(sed -n 's/^NEWASKS-VISIBLE //p' "$NEWOUT")

case "$old" in
[0-9a-f][0-9a-f][0-9a-f][0-9a-f],*) ;;
*) fail "old client got '$old'" ;;
esac
case "$oldvisible" in
[0-9a-f][0-9a-f][0-9a-f][0-9a-f],*) ;;
*) fail "old client got '$oldvisible' for the visible layout" ;;
esac
case "$new" in
'{"V":2,"L":'*) ;;
*) fail "new client got '$new'" ;;
esac
case "$newvisible" in
'{"V":2,"L":'*) ;;
*) fail "new client got '$newvisible' for the visible layout" ;;
esac

exit 0
