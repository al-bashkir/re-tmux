#!/bin/sh

# The items of an array option hold a string, a colour or a command. A set with
# -a adds to a string, a set of a colour replaces the old one, a colour that is
# not valid is refused, and a hook item is replaced by a new command. The items
# are listed with the keys 0, 1, 2, 10, 100 in number order and then the text
# keys; a list assigned without a key goes to the first keys that are free.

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

# A string item: -a adds to the old text, with no separator.
$TMUX set -s user-keys[3] 'ab' || fail "set 3"
$TMUX set -sa user-keys[3] 'cd' || fail "append 3"
want "append" "$($TMUX show -sv user-keys[3])" "abcd"
$TMUX set -sa user-keys[4] 'new' || fail "append 4"
want "append to none" "$($TMUX show -sv user-keys[4])" "new"
$TMUX set -s user-keys[3] 'x' || fail "replace 3"
want "replace" "$($TMUX show -sv user-keys[3])" "x"
$TMUX set -su user-keys[3] || fail "unset 3"
$TMUX set -su user-keys[4] || fail "unset 4"
want "none left" "$($TMUX show -s user-keys)" "user-keys"

# The keys 0, 1, 2, 10 and 100 are in number order, then the text keys.
for k in 100 apple 10 2 zoom 0 1; do
	$TMUX set -s user-keys[$k] "v$k" || fail "set $k"
done
want "order" "$($TMUX show -s user-keys | cut -d' ' -f1 | tr '\n' ' ')" \
	"user-keys[0] user-keys[1] user-keys[2] user-keys[10] user-keys[100] user-keys[apple] user-keys[zoom] "
want "order -v" "$($TMUX show -sv user-keys | tr '\n' ' ')" "v0 v1 v2 v10 v100 vapple vzoom "
want "loop" "$($TMUX display -p '#{O/v:#{?#{==:#{option_name},user-keys},#{option_array_key};,}}' | tr -d '\n')" \
	"0;1;2;10;100;apple;zoom;"

# A list with no key goes to the keys that are free, from the first one.
$TMUX set -su user-keys[1] || fail "unset 1"
$TMUX set -su user-keys[10] || fail "unset 10"
$TMUX set -sa user-keys 'p,q,r' || fail "assign"
want "free" "$($TMUX show -s user-keys | cut -d' ' -f1 | tr '\n' ' ')" \
	"user-keys[0] user-keys[1] user-keys[2] user-keys[3] user-keys[4] user-keys[100] user-keys[apple] user-keys[zoom] "
want "free value" "$($TMUX show -sv user-keys[3])" "q"
$TMUX set -s user-keys 'only' || fail "assign clears"
want "clear" "$($TMUX show -s user-keys)" "user-keys[0] only"

# A colour item.
$TMUX set -wg pane-colours[1] red || fail "colour 1"
want "colour" "$($TMUX show -wgv pane-colours[1])" "red"
$TMUX set -wg pane-colours[1] blue || fail "colour 1 again"
want "colour again" "$($TMUX show -wgv pane-colours[1])" "blue"
$TMUX set -wg pane-colours[20] '#102030' || fail "colour 20"
$TMUX set -wg pane-colours[3] colour200 || fail "colour 3"
want "colour list" "$($TMUX show -wg pane-colours | tr '\n' ';')" \
	"pane-colours[1] blue;pane-colours[3] colour200;pane-colours[20] #102030;"
out=$($TMUX set -wg pane-colours[2] nonsense 2>&1)
want "bad colour" "$out" "bad colour: nonsense"
want "bad colour kept" "$($TMUX show -wgv pane-colours[1])" "blue"
want "bad colour not added" "$($TMUX show -wg pane-colours[2])" "pane-colours[2] "
$TMUX set -wgu pane-colours[3] || fail "unset colour 3"
want "colour unset" "$($TMUX show -wg pane-colours | cut -d' ' -f1 | tr '\n' ' ')" \
	"pane-colours[1] pane-colours[20] "
$TMUX set -wgu pane-colours || fail "unset colours"
want "colours gone" "$($TMUX show -wg pane-colours)" "pane-colours"

# A command item is replaced by a new command; a command that does not parse is refused.
$TMUX set-hook -g after-new-window[3] 'display-message -p one' || fail "hook 3"
want "hook" "$($TMUX show -gv after-new-window[3])" "display-message -p one"
$TMUX set-hook -g after-new-window[3] 'display-message -p two ; display-message -p three' || fail "hook 3 again"
want "hook again" "$($TMUX show -gv after-new-window[3])" "display-message -p two ; display-message -p three"
out=$($TMUX set-hook -g after-new-window[3] 'no-such-command' 2>&1)
case "$out" in
*"no-such-command"*) ;;
*) fail "bad hook: '$out'" ;;
esac
want "hook kept" "$($TMUX show -gv after-new-window[3])" "display-message -p two ; display-message -p three"
$TMUX set-hook -g after-new-window[1] 'display-message -p first' || fail "hook 1"
want "hook order" "$($TMUX show -g after-new-window | cut -d' ' -f1 | tr '\n' ' ')" \
	"after-new-window[1] after-new-window[3] "
$TMUX set-hook -gu after-new-window || fail "unset hook"
want "hooks gone" "$($TMUX show -g after-new-window)" "after-new-window"

$TMUX kill-server 2>/dev/null
exit 0
