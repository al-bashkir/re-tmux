#!/bin/sh

# The key of an item of an array option keeps its bytes, also when they are not
# valid UTF-8 (here 0x80 and 0xe9), as in tmux 3.8: two keys that differ only in
# such a byte are two items, the items sort by the bytes of the keys, and
# show-options, show-hooks, a format, set-option -u and -o and a hook find the
# item by its key.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap "rm -rf $DIR; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || fail "new"

b80=$(printf '\200')
e9=$(printf '\351')

# want_file FILE TEXT...: the file has these lines.
want_file()
{
	f=$1
	shift
	printf '%s\n' "$@" >"$DIR/want"
	cmp -s "$DIR/want" "$f" || fail "$f: got $(od -c <"$f" | head -5)"
}

# Two keys that differ in one byte are two items.
$TMUX set -g "status-format[x${b80}y]" one || fail "set x80y"
$TMUX set -g "status-format[x${e9}y]" two || fail "set xe9y"
$TMUX set -g "status-format[b${b80}]" three || fail "set b80"
$TMUX set -g "status-format[a${e9}]" four || fail "set ae9"
$TMUX set -g "status-format[a${b80}]" five || fail "set a80"

# show-options: the items sort by the bytes of the keys, numbers first.
$TMUX show-options -g >"$DIR/all" || fail "show-options"
grep -a 'status-format\[[a-z]' "$DIR/all" >"$DIR/out"
want_file "$DIR/out" \
	"status-format[a${b80}] five" \
	"status-format[a${e9}] four" \
	"status-format[b${b80}] three" \
	"status-format[x${b80}y] one" \
	"status-format[x${e9}y] two"

# One item by its key, with the name and as a value.
$TMUX show-options -g "status-format[x${e9}y]" >"$DIR/out" || fail "show one"
want_file "$DIR/out" "status-format[x${e9}y] two"
$TMUX show-options -gv "status-format[x${b80}y]" >"$DIR/out" || fail "show -v"
want_file "$DIR/out" one

# The same for the template of a format that gives the key.
$TMUX show-options -g -F '#{option_array_key}' "status-format[x${b80}y]" >"$DIR/out" ||
	fail "show -F"
want_file "$DIR/out" "x${b80}y"

# set -a on a key adds to that item only.
$TMUX set -ga "status-format[x${b80}y]" "+" || fail "set -a"
$TMUX show-options -gv "status-format[x${b80}y]" >"$DIR/out"
want_file "$DIR/out" "one+"
$TMUX show-options -gv "status-format[x${e9}y]" >"$DIR/out"
want_file "$DIR/out" two

# set -o does not replace an item that is there, and takes a key that is free.
$TMUX set -go "status-format[x${e9}y]" no 2>/dev/null && fail "set -o replaced"
$TMUX set -go "status-format[x${e9}z]" new || fail "set -o new key"
$TMUX show-options -gv "status-format[x${e9}z]" >"$DIR/out"
want_file "$DIR/out" new

# A format finds an item of an option by its name and key.
$TMUX display-message -p "#{status-format[x${b80}y]}" >"$DIR/out" || fail "format"
want_file "$DIR/out" "one+"
$TMUX display-message -p "#{status-format[x${e9}y]}" >"$DIR/out" || fail "format 2"
want_file "$DIR/out" two

# The loop over options gives the keys.
$TMUX display-message -p \
	'#{O/g:#{?#{m:status-format,#{option_name}},#{?option_array_key,#{option_array_key};,},}}' |
	tr ';' '\n' | grep -a '^[a-z]' >"$DIR/out"
want_file "$DIR/out" "a${b80}" "a${e9}" "b${b80}" "x${b80}y" "x${e9}y" "x${e9}z"

# set -u removes one item only.
$TMUX set -gu "status-format[a${b80}]" || fail "set -u"
$TMUX show-options -g >"$DIR/all"
grep -a 'status-format\[a' "$DIR/all" >"$DIR/out"
want_file "$DIR/out" "status-format[a${e9}] four"

# A hook has keys too.
$TMUX set-hook -g "after-new-window[BAD${b80}]" "display-message x" || fail "hook 1"
$TMUX set-hook -g "after-new-window[BAD${e9}]" "display-message y" || fail "hook 2"
$TMUX show-hooks -g >"$DIR/all" || fail "show-hooks"
grep -a 'after-new-window\[BAD' "$DIR/all" >"$DIR/out"
want_file "$DIR/out" \
	"after-new-window[BAD${b80}] display-message x" \
	"after-new-window[BAD${e9}] display-message y"
$TMUX set-hook -gu "after-new-window[BAD${b80}]" || fail "hook -u"
$TMUX show-hooks -g >"$DIR/all"
grep -a 'after-new-window\[BAD' "$DIR/all" >"$DIR/out"
want_file "$DIR/out" "after-new-window[BAD${e9}] display-message y"

# A user-keys option and a key of a session option, in the session scope too.
$TMUX set -s "command-alias[q${b80}]" "qa=display-message" || fail "alias"
$TMUX show-options -s >"$DIR/all"
grep -a 'command-alias\[q' "$DIR/all" >"$DIR/out"
want_file "$DIR/out" "command-alias[q${b80}] qa=display-message"

$TMUX display -p ok >/dev/null 2>&1 || fail "the server has gone"
exit 0
