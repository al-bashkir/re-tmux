#!/bin/sh

# The keys of the items of an array option are strings (tmux 1117caaf09): a key
# that is a number is kept plain ("007" is "7") and sorts first, by value, then
# the other keys by text. show-options, set-option -u and -o, and the formats of
# the O loop use them.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
want() {
	[ "$2" = "$3" ] || fail "$1: '$2', not '$3'"
}

$TMUX new -d -x80 -y24 cat || exit 1

# Text keys, numbers first and by value. user-keys has no default items.
$TMUX set -s user-keys[zoom] 'zz' || fail "set zoom"
$TMUX set -s user-keys[10] 'ten' || fail "set 10"
$TMUX set -s user-keys[2] 'two' || fail "set 2"
$TMUX set -s user-keys[apple] 'aa' || fail "set apple"
want "show -s" "$($TMUX show -s user-keys | cut -d' ' -f1 | tr '\n' ' ')" \
	"user-keys[2] user-keys[10] user-keys[apple] user-keys[zoom] "
want "show -sv" "$($TMUX show -sv user-keys | tr '\n' ' ')" "two ten aa zz "

# Numbers are plain: 007 is 7, also to read.
$TMUX set -s user-keys[007] 'seven' || fail "set 007"
want "007" "$($TMUX show -sv user-keys[7])" "seven"
want "007 read" "$($TMUX show -sv user-keys[0007])" "seven"
want "name" "$($TMUX show -s user-keys[7])" "user-keys[7] seven"
want "text key" "$($TMUX show -s user-keys[zoom])" "user-keys[zoom] zz"

# The default items have the keys 0 and up.
want "default" "$($TMUX show -g status-format | cut -d' ' -f1 | head -n 1)" "status-format[0]"

# -o and -u work on a key.
$TMUX set -so user-keys[zoom] 'x' 2>/dev/null && fail "-o replaced zoom"
want "-o" "$($TMUX show -sv user-keys[zoom])" "zz"
$TMUX set -su user-keys[zoom] || fail "-u zoom"
want "-u" "$($TMUX show -sv user-keys[zoom])" ""
$TMUX set -su user-keys[7] || fail "-u 7"
want "-u 7" "$($TMUX show -s user-keys | grep -c '\[7\]')" "0"

# A key that is not a key.
out=$($TMUX set -s "user-keys[99999999999]" x 2>&1)
case "$out" in
*" option: user-keys[99999999999]") ;;
*) fail "[99999999999]: '$out'" ;;
esac
out=$($TMUX set -s 'user-keys[a]b' x 2>&1)
case "$out" in
*" option: user-keys[a]b") ;;
*) fail "[a]b: '$out'" ;;
esac
out=$($TMUX set -s 'exit-empty[x]' on 2>&1)
want "not an array" "$out" "not an array: exit-empty[x]"

# The O loop and the format of an option have the key.
want "loop" "$($TMUX display -p '#{O/v:#{?#{==:#{option_name},user-keys},#{option_array_key}=#{option_array_index};,}}' | tr -d '\n')" "2=2;10=10;apple=apple;"
want "format" "$($TMUX display -p '#{user-keys[apple]}')" "aa"

$TMUX kill-server 2>/dev/null
exit 0
