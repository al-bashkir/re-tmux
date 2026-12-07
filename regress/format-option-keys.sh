#!/bin/sh

# A format finds an option by its name, with a key for an item of an array
# option (a key can have leading zeros, an unknown key or a key on an option
# that is not an array gives the value of the option or nothing). The option
# is the one of the pane, the window, the session or the global ones, in this
# order of the search; a user option has its own value.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

# check FORMAT WANT: the format of the pane gives this text.
check()
{
	got=$($TMUX display-message -p -t one:0.0 "$1" 2>&1)
	[ "$got" = "$2" ] || fail "$1: got '$got', want '$2'"
}

$TMUX new -d -x80 -y24 -s one -n w1 'sleep 100' || exit 1
$TMUX set -g @a 1 || fail "set @a"
$TMUX set -g status-format[1] second || fail "set status-format"
$TMUX set -g pane-colours[2] red || fail "set pane-colours"
$TMUX set -p -t one:0.0 @pp pane || fail "set pane option"
$TMUX set -w -t one:0 @ww window || fail "set window option"
$TMUX set -t one @ss sess || fail "set session option"
$TMUX set -w -t one:0 monitor-activity on || fail "set monitor-activity"
$TMUX set -p -t one:0.0 window-style fg=red || fail "set window-style"

check '#{@a}' 1
check '#{@pp}' pane
check '#{@ww}' window
check '#{@ss}' sess
check '#{@nosuch}' ''
check '#{@a[0]}' 1
check '#{status-format[1]}' second
check '#{status-format[01]}' second
check '#{status-format[5]}' ''
check '#{status-format[x]}' ''
check '#{status-format[]}' ''
check '#{pane-colours[2]}' red
check '#{pane-colours[02]}' red
check '#{pane-colours}' red
check '#{history-limit}' 2000
check '#{history-limit[0]}' 2000
check '#{monitor-activity}' 1
check '#{window-style}' fg=red
check '#{status}' on
check '#{prefix}' C-b
check '#{nosuch-option}' ''
check '#{command-alias[0]}' 'split-pane=split-window'
check '#{command-alias[zz]}' ''
check '#{E:status-format[1]}' second
check '#{T:status-format[1]}' second

$TMUX kill-server 2>/dev/null
rm -rf "$OUT"
exit 0
