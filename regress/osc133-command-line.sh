#!/bin/sh
# Fails on tmux 3.8 on purpose: OSC 133 C gives the command line in pane_command_line.

# OSC 133 C can carry the command line, URL encoded, as cmdline_url=. tmux
# decodes it and escapes it as a name. A bad escape gives no command line. A
# name may now have a tab or a newline, which is escaped too.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

. ./regress-common.inc

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -s keep 'sleep 100' || exit 1
$TMUX set-hook -g pane-command-started 'set -gF @line "<#{hook_command_line}>"' || exit 1

# check NAME ARGUMENTS WANT: a pane sends OSC 133 C with ARGUMENTS.
check() {
	$TMUX new -d -s "$1" "printf '\033]133;C$2\007\033]2;DONE\007'; sleep 100" || exit 1
	wait_for_output DONE $TMUX display -p -t "$1:" '#{pane_title}' ||
		fail "$1: no output"
	out=$($TMUX display -p -t "$1:" '#{pane_command_line}')
	[ "$out" = "$3" ] || fail "$1: got '$out', want '$3'"
}

check plain ';cmdline_url=ls%%20-l%%3Becho' 'ls -l;echo'
wait_for_output '<ls -l;echo>' $TMUX show -gv @line ||
	fail "hook: '$($TMUX show -gv @line)'"
check later ';k=v;cmdline_url=make;x=y' 'make'
check escaped ';cmdline_url=a%%0Ab%%09c%%23(d)\\e' 'a\nb\tc_(d)\\e'
check none ';k=v' ''
check short ';cmdline_url=a%%4' ''
check bad ';cmdline_url=a%%zz' ''
check zero ';cmdline_url=a%%00b' ''

$TMUX rename-window -t keep: "$(printf 'a\tb\nc')" || fail "rename-window"
out=$($TMUX display -p -t keep: '#{window_name}')
[ "$out" = 'a\tb\nc' ] || fail "window name: '$out'"

$TMUX kill-server 2>/dev/null
exit 0
