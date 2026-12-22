#!/bin/sh

# Fails on tmux 3.8 on purpose: display-panes takes -P
# display-panes as panes-mode: the flags that go (-b) and are checked, the keys
# (letters for pane 10 and up, any other key closes, -N ignores keys, q always
# closes), the time option, a click on a pane, the hooks, and the drawing of
# the borders between the panes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d) || exit 1
TMUX_TMPDIR="$TMP"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$TMP"
}
trap cleanup EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

wait_format()
{
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($TMUX display-message -p -t "$1" "$2" 2>/dev/null)
		[ "$got" = "$3" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	fail "$1: expected '$3' for $2, got '$got'"
}

wait_option()
{
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($TMUX show -gv "$1" 2>/dev/null)
		[ "$got" = "$2" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	fail "$1: expected '$2', got '$got'"
}

# The mode is still there after a key had time to be handled.
still_mode()
{
	sleep 0.5
	got=$($TMUX display-message -p -t "$1" '#{pane_mode}')
	[ "$got" = "panes-mode" ] || fail "$1: $2: mode is '$got'"
}

$TMUX new-session -d -s m -x 80 -y 24 'cat' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new-session -d -s out -x 80 -y 24 "env TERM=xterm-256color $TMUX attach -t m" ||
	exit 1
i=0
while [ "$i" -lt 50 ]; do
	[ "$($TMUX list-clients -F x | grep -c x)" -eq 1 ] && break
	sleep 0.2
	i=$((i + 1))
done
[ "$($TMUX list-clients -F x | grep -c x)" -eq 1 ] || fail "no client"
OUTER=$($TMUX2 list-panes -a -F '#{pane_id}' | head -1)
[ -n "$OUTER" ] || fail "no outer pane"

# -b is not a flag and a bad duration is an error.
out=$($TMUX display-panes -b 2>&1)
[ $? -ne 0 ] || fail "display-panes -b worked"
case "$out" in
*"unknown flag -b"*) ;;
*) fail "display-panes -b said '$out'" ;;
esac
out=$($TMUX display-panes -d abc 2>&1)
rc=$?
[ "$rc" -eq 1 ] || fail "display-panes -d abc returned $rc"
case "$out" in
*"delay invalid"*) ;;
*) fail "display-panes -d abc said '$out'" ;;
esac
$TMUX list-commands display-panes | grep -F -q \
    '[-kNPZ] [-d duration] [-s source-window] [-t target-pane] [template]' ||
	fail "display-panes usage is wrong"
wait_format m:0.0 '#{pane_in_mode}' 0

# The options are window options.
$TMUX show -gw | grep -q '^display-panes-format ' ||
	fail "display-panes-format is not a window option"
$TMUX show -g | grep -q '^display-panes' &&
	fail "display-panes options are session options"

# The mode is entered in the target pane, and the hooks tell about it.
p0=$($TMUX display-message -p -t m:0.0 '#{pane_id}')
$TMUX set -g @me none || exit 1
$TMUX set -g @mx none || exit 1
$TMUX set-hook -g pane-mode-entered \
    'set -gF @me "#{hook}:#{hook_pane}:#{hook_current_mode}:#{hook_previous_mode}"' ||
	exit 1
$TMUX set-hook -g pane-mode-exited \
    'set -gF @mx "#{hook}:#{hook_pane}:#{hook_current_mode}:#{hook_previous_mode}"' ||
	exit 1
$TMUX display-panes -d 0 -t "$p0" || fail "display-panes failed"
wait_option @me "pane-mode-entered:$p0:panes-mode:"
$TMUX send-keys -t "$p0" Escape || fail "Escape failed"
wait_format "$p0" '#{pane_in_mode}' 0
wait_option @mx "pane-mode-exited:$p0::panes-mode"
$TMUX set-hook -gu pane-mode-entered
$TMUX set-hook -gu pane-mode-exited

# The default time is a window option: 300 ms is enough to close the mode.
$TMUX set -g display-panes-time 300 || fail "set display-panes-time failed"
$TMUX display-panes -t "$p0" || fail "display-panes with the time failed"
wait_format "$p0" '#{pane_mode}' 'panes-mode'
wait_format "$p0" '#{pane_in_mode}' 0
$TMUX set -gu display-panes-time

# A key that is not a pane closes the mode without the template. -N ignores
# the keys, but q still closes.
$TMUX split-window -d -t m:0 'cat' || exit 1
p1=$($TMUX display-message -p -t m:0.1 '#{pane_id}')
$TMUX set -g @picked none || exit 1
$TMUX display-panes -d 0 -t "$p0" 'set -g @picked %%' || fail "display-panes x failed"
wait_format "$p0" '#{pane_mode}' 'panes-mode'
$TMUX send-keys -t "$p0" x || fail "x failed"
wait_format "$p0" '#{pane_in_mode}' 0
sleep 0.3
wait_option @picked none

$TMUX display-panes -N -d 0 -t "$p0" 'set -g @picked %%' || fail "display-panes -N failed"
wait_format "$p0" '#{pane_mode}' 'panes-mode'
$TMUX send-keys -t "$p0" 1 || fail "1 failed"
still_mode "$p0" "-N and 1"
$TMUX send-keys -t "$p0" x || fail "x failed"
still_mode "$p0" "-N and x"
wait_option @picked none
$TMUX send-keys -t "$p0" q || fail "q failed"
wait_format "$p0" '#{pane_in_mode}' 0

# A click on the area of a pane picks it.
$TMUX display-panes -d 0 -t "$p0" 'set -g @picked %%' || fail "display-panes click failed"
wait_format "$p0" '#{pane_mode}' 'panes-mode'
$TMUX2 send-keys -t "$OUTER" -l "$(printf '\033[<0;40;20M\033[<0;40;20m')"
wait_format "$p0" '#{pane_in_mode}' 0
wait_option @picked "$p1"
$TMUX kill-pane -t "$p1" || exit 1

# Eleven panes: the keys a to z give the panes from 10.
i=0
while [ "$i" -lt 10 ]; do
	$TMUX split-window -d -t m:0 'cat' || exit 1
	$TMUX select-layout -t m:0 tiled || exit 1
	i=$((i + 1))
done
last=$($TMUX display-message -p -t m:0.10 '#{pane_id}')
[ -n "$last" ] || fail "no pane 10"
$TMUX set -g @picked none || exit 1
$TMUX display-panes -d 0 -t "$p0" 'set -g @picked %%' || fail "display-panes letters failed"
wait_format "$p0" '#{pane_mode}' 'panes-mode'
$TMUX send-keys -t "$p0" a || fail "a failed"
wait_format "$p0" '#{pane_in_mode}' 0
wait_option @picked "$last"

exit 0
