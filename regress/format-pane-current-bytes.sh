#!/bin/sh

# The name and the directory of the process of a pane keep their bytes when the
# bytes are not valid UTF-8 (here 0xe9 and 0x80), as in tmux 3.8:
# #{pane_current_path} gives the directory as it is, and #{pane_current_command}
# gives the first word of the name, or nothing when the name is not valid UTF-8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -LtestFB$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$DIR"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$DIR"
}
trap cleanup EXIT

$TMUX new-session -d -s t sleep 100 || fail "new-session failed"

# checkdir BYTE: a pane that starts in a directory with the byte in its name.
checkdir()
{
	dir="$DIR/d$1x"
	mkdir "$dir" || fail "mkdir failed"
	id=$($TMUX new-window -d -P -F '#{pane_id}' -t t: -c "$dir" 'sleep 100') ||
		fail "new-window -c failed"
	want=$(printf '%s\n' "$dir" | od -An -c)
	i=0
	while :; do
		got=$($TMUX display-message -p -t "$id" '#{pane_current_path}' | od -An -c)
		[ "$got" = "$want" ] && break
		i=$((i + 1))
		[ $i -lt 100 ] || fail "path of '$dir': got '$got', want '$want'"
		sleep 0.1
	done
}

# checkname NAME WANT: run a copy of sleep with this name in a new window, and
# compare the program name that the format gives with WANT (a printf format).
n=0
checkname()
{
	n=$((n + 1))
	mkdir "$DIR/$n" || fail "mkdir failed"
	cp /bin/sleep "$DIR/$n/$1" || fail "cannot copy sleep"
	$TMUX new-window -d -t t: "exec \"$DIR/$n/$1\" 100" ||
		fail "new-window '$1' failed"
	pid=$($TMUX display-message -p -t t:'{end}' '#{pane_pid}')
	i=0
	while [ "$(readlink /proc/$pid/exe)" != "$DIR/$n/$1" ]; do
		i=$((i + 1))
		[ $i -lt 100 ] || fail "the program '$1' did not start"
		sleep 0.1
	done
	got=$($TMUX display-message -p -t t:'{end}' '#{pane_current_command}' |
		od -An -c)
	want=$(printf -- "$2\n" | od -An -c)
	[ "$got" = "$want" ] || fail "program '$1': got '$got', want '$want'"
}

checkdir "$(printf '\351')"
checkdir "$(printf '\200')"
checkdir "$(printf 'a\351b\200')"

checkname "$(printf 'a\351')" 'a'
checkname "$(printf 'a\200')" 'a'
checkname "$(printf '\351bad')" ''
checkname "$(printf '\200bad')" ''
checkname "$(printf 'a\351b')" ''
checkname "$(printf 'a\200b')" ''

exit 0
