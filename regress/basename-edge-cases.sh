#!/bin/sh

# The last part of a path, as POSIX basename gives it, for the name of a new
# window (the command "/usr/bin/." gives the name ".") and for the format
# modifier b: ("/" and "//" give "/", an empty value gives "."). A path with
# slashes at the end ("/usr/bin/") gives the part before them. These did stop
# the server.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d)
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -LtestBE$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# The windows keep their first name, and a window whose command did not run
# stays.
$TMUX new-session -d -s t sleep 100 || fail "new-session failed"
$TMUX set -g automatic-rename off || fail "set automatic-rename failed"
$TMUX set -g remain-on-exit on || fail "set remain-on-exit failed"

# check_name COMMAND NAME: a new window with this command has this name.
check_name()
{
	$TMUX new-window -d -t t: "$1" || fail "new-window '$1' failed"
	name=$($TMUX display-message -p -t t:'{end}' '#{window_name}') ||
		fail "the server stopped after the command '$1'"
	[ "$name" = "$2" ] || fail "command '$1': name '$name', expected '$2'"
}

check_name / /
check_name // /
check_name /usr/bin/ bin
check_name /usr/bin// bin
check_name /usr/bin/. .
check_name /usr/.. ..
check_name /usr/bin/sh sh

# check_format VALUE RESULT: the format modifier b: of a user option.
check_format()
{
	$TMUX set -g @path "$1" || fail "set @path '$1' failed"
	value=$($TMUX display-message -p '#{b:@path}') ||
		fail "the server stopped for the value '$1'"
	[ "$value" = "$2" ] || fail "b: of '$1': '$value', expected '$2'"
}

check_format / /
check_format // /
check_format /usr/bin/ bin
check_format /usr/bin/. .
check_format /usr/.. ..
check_format a/b b
check_format x x
check_format '' .

exit 0
