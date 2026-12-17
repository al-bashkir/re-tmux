#!/bin/sh

# How an option is found along the chain of its sets, as in tmux 3.8:
# - a pane looks in its own options, then in those of its window, then in the global window
#   options; a session looks in its own options, then in the global session options;
# - set -p, set -w and set -g set one level only; -u removes the entry of one level, and -U on a
#   window removes the entries of its panes too;
# - the global level gets its default value back after -u (an array gets its default items);
# - a pane takes the options of the window that it is in now, also after break-pane and join-pane;
# - an array option in a child level has only the items that this level sets, and show -A adds the
#   items of the parents with a star;
# - a name with the other spelling (cursor-color) finds the same option, also in a format.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
HOME="$OUT"
export TMUX_TMPDIR HOME
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	cd /
	$TMUX kill-server 2>/dev/null
	rm -rf "$OUT"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# A client that stops on a panic leaves a file in the directory where it runs.
cd "$OUT" || exit 1

# is WHAT EXPECTED CMD...: the output of the command is EXPECTED.
is()
{
	what=$1
	want=$2
	shift 2
	got=$($TMUX "$@" 2>&1)
	[ "$got" = "$want" ] || fail "$what: '$got', not '$want'"
}

$TMUX new -d -x80 -y24 -s main 'sleep 100' || fail "new-session"
$TMUX split-window -d -t main:0 'sleep 100' || fail "split-window"
$TMUX new-window -d -t main 'sleep 100' || fail "new-window"
$TMUX new -d -x80 -y24 -s other 'sleep 100' || fail "new-session other"
P1=$($TMUX list-panes -t main:0 -F '#{pane_id}' | head -1)
P2=$($TMUX list-panes -t main:0 -F '#{pane_id}' | tail -1)
W1=$($TMUX list-windows -t main -F '#{window_id}' | tail -1)

# A pane, its window and the global window options.
is global-default default show -gwv window-style
is pane-default default show -pAv -t $P1 window-style
$TMUX set -gw window-style bg=red || fail "set -gw"
is pane-global bg=red show -pAv -t $P1 window-style
is window-global bg=red show -wAv -t main:0 window-style
is pane-own-empty "" show -pv -t $P1 window-style
$TMUX set -w -t main:0 window-style bg=blue || fail "set -w"
is pane-window-1 bg=blue show -pAv -t $P1 window-style
is pane-window-2 bg=blue show -pAv -t $P2 window-style
is other-window bg=red show -wAv -t $W1 window-style
$TMUX set -p -t $P1 window-style bg=green || fail "set -p"
is pane-own bg=green show -pAv -t $P1 window-style
is pane-sibling bg=blue show -pAv -t $P2 window-style
is pane-list-own "window-style bg=green" show -p -t $P1 window-style
$TMUX show -pA -t $P1 | grep -q '^pane-border-lines\* single$' || fail "show -pA: no inherited line"
$TMUX set -pu -t $P1 window-style || fail "set -pu"
is pane-unset bg=blue show -pAv -t $P1 window-style
is pane-list-unset "" show -p -t $P1 window-style

# -U on a window removes the entries of its panes, and its own.
$TMUX set -p -t $P1 window-style bg=green || fail "set -p again"
$TMUX set -w -t main:0 -U window-style || fail "set -U"
is pane-after-U bg=red show -pAv -t $P1 window-style
is window-after-U bg=red show -wAv -t main:0 window-style
$TMUX set -w -t main:0 window-style bg=blue || fail "set -w again"
$TMUX set -wu -t main:0 window-style || fail "set -wu"
is pane-after-wu bg=red show -pAv -t $P2 window-style
$TMUX set -gwu window-style || fail "set -gwu"
is global-after-u default show -gwv window-style
is global-list-after-u "window-style default" show -gw window-style

# A session and the global session options.
is session-default "[#{session_name}] " show -Av -t main status-left
$TMUX set -t main status-left X || fail "set status-left"
is session-own X show -Av -t main status-left
is session-other "[#{session_name}] " show -Av -t other status-left
is session-global "[#{session_name}] " show -gv status-left
$TMUX set -t main -u status-left || fail "set -u status-left"
is session-unset "[#{session_name}] " show -Av -t main status-left

# A user option: pane, window, session or global, whichever is nearest.
$TMUX set -g @u gl || fail "set -g @u"
is user-global gl show -Av -t main @u
$TMUX set -w -t main:0 @u win || fail "set -w @u"
is user-window win show -wAv -t main:0 @u
is user-pane-window win show -pAv -t $P1 @u
is user-session gl show -Av -t main @u
$TMUX set -p -t $P1 @u pane || fail "set -p @u"
is user-pane pane show -pAv -t $P1 @u
is user-pane-sibling win show -pAv -t $P2 @u
is user-pane-list "@u pane" show -pA -t $P1 @u
$TMUX set -gu @u || fail "set -gu @u"
is user-gone "invalid option: @u" show -gv @u

# An array option of a session: the child has only its own items, show -A adds the others.
is array-child-empty "" show -t main status-format
out=$($TMUX show -A -t main status-format | cut -c1-17 | tr '\n' ' ')
[ "$out" = "status-format[0]* status-format[1]* status-format[2]* " ] ||
	fail "show -A array: '$out'"
$TMUX set -t main 'status-format[1]' hello || fail "set status-format[1]"
is array-own "status-format[1] hello" show -t main status-format
is array-own-a "status-format[1] hello" show -A -t main status-format
is array-own-key hello show -Av -t main 'status-format[1]'
is array-own-no-key "" show -Av -t main 'status-format[0]'
out=$($TMUX show -Av -t other 'status-format[1]' | cut -c1-14)
[ "$out" = "#[align=left]#" ] || fail "array of the other session: '$out'"
$TMUX set -t main -u 'status-format[1]' || fail "set -u item"
is array-item-gone "status-format" show -t main status-format
$TMUX set -t main -u status-format || fail "set -u array"
is array-gone "" show -t main status-format

# The global array: set, add, set one item, remove one item, and the default after -u.
$TMUX set -g update-environment A || fail "set update-environment"
is genv-1 "update-environment[0] A" show -g update-environment
$TMUX set -ga update-environment B || fail "set -ga"
is genv-2 "update-environment[0] A
update-environment[1] B" show -g update-environment
$TMUX set -g 'update-environment[5]' C || fail "set item 5"
is genv-3 "update-environment[0] A
update-environment[1] B
update-environment[5] C" show -g update-environment
$TMUX set -gu 'update-environment[5]' || fail "set -u item 5"
is genv-4 "update-environment[0] A
update-environment[1] B" show -g update-environment
$TMUX set -gu update-environment || fail "set -gu update-environment"
out=$($TMUX show -g update-environment | head -1)
[ "$out" = "update-environment[0] DISPLAY" ] || fail "update-environment default: '$out'"

# An array option of a window and of a pane (pane-colours has window and pane scope).
is wcol-empty "pane-colours" show -wA -t main:0 pane-colours
$TMUX set -w -t main:0 'pane-colours[3]' red || fail "set -w pane-colours"
is wcol-own "pane-colours[3] red" show -w -t main:0 pane-colours
is pcol-inherited "pane-colours[3]* red" show -pA -t $P1 pane-colours
$TMUX set -p -t $P1 'pane-colours[4]' blue || fail "set -p pane-colours"
is pcol-own "pane-colours[4] blue" show -p -t $P1 pane-colours
is pcol-own-a "pane-colours[4] blue" show -pA -t $P1 pane-colours
is pcol-sibling "pane-colours[3]* red" show -pA -t $P2 pane-colours
is pcol-no-key "" show -pAv -t $P1 'pane-colours[3]'
$TMUX set -pu -t $P1 pane-colours || fail "set -pu pane-colours"
is pcol-unset "pane-colours[3]* red" show -pA -t $P1 pane-colours
$TMUX set -wu -t main:0 pane-colours || fail "set -wu pane-colours"

# The server array.
$TMUX set -s 'command-alias[100]' 'foo=display-message -p x' || fail "set command-alias"
is alias-set 'command-alias[100] "foo=display-message -p x"' \
	show -s 'command-alias[100]'
$TMUX set -su 'command-alias[100]' || fail "set -su command-alias"
out=$($TMUX show -s command-alias | grep -c '^command-alias\[100\]')
[ "$out" = 0 ] || fail "command-alias[100] is still there"

# A pane takes the options of the window that it is in now.
$TMUX set -w -t main:0 window-style bg=blue || fail "set -w before break"
is move-before bg=blue show -pAv -t $P1 window-style
$TMUX break-pane -d -s $P1 -t main:7 || fail "break-pane"
is move-broken default show -pAv -t $P1 window-style
$TMUX set -w -t main:7 window-style bg=cyan || fail "set -w main:7"
is move-new-window bg=cyan show -pAv -t $P1 window-style
$TMUX join-pane -d -s $P1 -t main:0 || fail "join-pane"
is move-joined bg=blue show -pAv -t $P1 window-style
$TMUX set -p -t $P1 @u kept || fail "set -p @u kept"
$TMUX swap-pane -d -s $P1 -t $P2 || fail "swap-pane"
is swap-own kept show -pAv -t $P1 @u
is swap-other win show -pAv -t $P2 @u

# The other spelling of a name finds the option, in a command and in a format.
is alias-format-before "" display-message -p '#{cursor-color}'
$TMUX set -g cursor-color red || fail "set cursor-color"
is alias-format red display-message -p '#{cursor-color}'
is alias-format-main red display-message -p '#{cursor-colour}'
is alias-show red show -gv cursor-color

exit 0
