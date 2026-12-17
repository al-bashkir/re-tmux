#!/bin/sh

# A user option or a hook with a name that has bytes that are not valid UTF-8
# (\200 and \351) works as one option: set, add to, set once, read as a value
# and in a format, unset, and run as a hook (set-hook -R, set-hook -E). The
# value of a user option has its bytes too. The names are used one at a time:
# the output of show-options with the name is not in this script.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
. ./regress-common.inc

fail()
{
	echo "$*" >&2
	stop_server $TMUX
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	stop_server $TMUX
	rm -rf "$OUT"
}
trap cleanup EXIT

# is WANT COMMAND...: the output of the command is WANT.
is()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1)
	[ "$got" = "$want" ] ||
		fail "$*: got '$(printf %s "$got" | od -c | head -3)', want '$want'"
}

for byte in '\200' '\351'; do
	$TMUX new-session -d -x 80 -y 24 -s s1 sleep 100 || fail "new-session failed"
	bad=$(printf "x${byte}y")
	name="@$bad"

	# Set, add to, read.
	$TMUX set -g "$name" a || fail "$byte: set failed"
	is a show -gv "$name"
	is a display -p "#{$name}"
	is yes display -p "#{?$name,yes,no}"
	is a display -p "#{E:$name}"
	is a display -p "#{T:$name}"
	$TMUX set -ga "$name" b || fail "$byte: set -a failed"
	is ab show -gv "$name"
	$TMUX set -g "$name" "v${bad}v" || fail "$byte: set value failed"
	is "v${bad}v" show -gv "$name"
	is "v${bad}v" display -p "#{$name}"

	# Set once: the second set is an error, and with -q it does nothing.
	is "already set: $name" set -go "$name" c
	is "v${bad}v" show -gv "$name"
	is "" set -gqo "$name" c

	# A set of another scope has its own value.
	$TMUX set -w "$name" w || fail "$byte: set -w failed"
	is w show -wv "$name"
	is w display -p "#{$name}"
	is w list-windows -F "#{$name}"
	$TMUX set -wu "$name" || fail "$byte: set -wu failed"
	is "v${bad}v" display -p "#{$name}"
	$TMUX set -p "$name" p || fail "$byte: set -p failed"
	is p show -pv "$name"
	is p list-panes -F "#{$name}"
	$TMUX set -pu "$name" || fail "$byte: set -pu failed"
	$TMUX set "$name" s || fail "$byte: set in the session failed"
	is s show -v "$name"
	is s list-sessions -F "#{$name}"
	$TMUX set -u "$name" || fail "$byte: set -u failed"
	$TMUX set -s "$name" srv || fail "$byte: set -s failed"
	is srv show -sv "$name"
	$TMUX set -su "$name" || fail "$byte: set -su failed"

	# The value comes with -F from a format.
	$TMUX set -gF "$name" '#{session_name}' || fail "$byte: set -F failed"
	is s1 show -gv "$name"

	is s1 display -p "#{E:$name}"

	# Hooks: the name of a hook is a user option that holds a command.
	$TMUX set -g @fired no || fail "$byte: set @fired failed"
	$TMUX set-hook -g "$name" 'set -g @fired yes' || fail "$byte: set-hook failed"
	is 'set -g @fired yes' show -gv "$name"
	is no show -gv @fired
	$TMUX set-hook -R "$name" || fail "$byte: set-hook -R failed"
	is yes show -gv @fired
	$TMUX set -g @fired no
	$TMUX set-hook -E "$name" || fail "$byte: set-hook -E failed"
	is yes show -gv @fired
	$TMUX set-hook -ga "$name" ' ' || fail "$byte: set-hook -a failed"
	is 'set -g @fired yes ' show -gv "$name"
	$TMUX set-hook -gu "$name" || fail "$byte: set-hook -u failed"
	$TMUX set -g @fired no
	$TMUX set-hook -R "$name" || fail "$byte: set-hook -R of a hook that is gone failed"
	$TMUX set-hook -E "$name" || fail "$byte: set-hook -E of a hook that is gone failed"
	is no show -gv @fired

	# Unset: the option is gone, in the commands and in a format.
	$TMUX set -g "$name" gone || fail "$byte: set gone failed"
	$TMUX set -gu "$name" || fail "$byte: set -u failed"
	is "invalid option: $name" show -gv "$name"
	is "[]" display -p "[#{$name}]"
	is "" set -gu "$name"
	is "invalid option: $name" show-hooks -g "$name"
	is "invalid option: nohook$bad" show-hooks -g "nohook$bad"

	# The order among other user options: the name sorts by its bytes, after
	# the names that are ASCII.
	# (A name that was a hook is not listed by show-options.)
	$TMUX set -g @a ua
	$TMUX set -g @q~ ud
	$TMUX set -g "@q$(printf "$byte")" ub
	$TMUX set -g @qz uc
	got=$($TMUX show -g -F '#{option_value}' | grep -a '^u[a-d]$' |
		tr '\n' '|')
	[ "$got" = "ua|uc|ud|ub|" ] ||
		fail "$byte: order: got '$got', want 'ua|uc|ud|ub|'"

	stop_server $TMUX
done

exit 0
