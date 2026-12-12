#!/bin/sh

# set-hook: the value of a hook can have a %if directive. Its format is expanded
# when the hook is set (it reads options, also the global session options that
# the hook is stored in), so the hook has the commands of the branch that is
# true then, and a change of the option later does not change the hook.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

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

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"

# The true branch is the hook.
$TMUX set -g @x 1 || fail "set @x"
$TMUX set-hook -g after-new-window "%if #{==:#{@x},1}
set -g @ran yes
%else
set -g @ran no
%endif" || fail "set-hook with %if"
$TMUX new-window -d sleep 100 || fail "new-window"
want "true branch" "$($TMUX show -gv @ran)" yes

# A change of the option does not change the hook that is set.
$TMUX set -g @x 0 || fail "set @x 0"
$TMUX new-window -d sleep 100 || fail "new-window 2"
want "hook kept" "$($TMUX show -gv @ran)" yes

# The hook is set again with the false branch, also on a window.
$TMUX set-hook -g after-new-window "%if #{==:#{@x},1}
set -g @ran yes
%else
set -g @ran no
%endif" || fail "set-hook again"
$TMUX new-window -d sleep 100 || fail "new-window 3"
want "false branch" "$($TMUX show -gv @ran)" no
$TMUX set-hook -w -t s1:0 after-split-window "%if #{==:#{@x},0}
set -g @split yes
%endif" || fail "set-hook on a window"
$TMUX split-window -d -t s1:0 sleep 100 || fail "split-window"
want "window hook" "$($TMUX show -gv @split)" yes

exit 0
