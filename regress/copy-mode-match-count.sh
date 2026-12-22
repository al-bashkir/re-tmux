#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 has no match number in copy mode.

PATH=/bin:/usr/bin
TERM=screen
LANG=C.UTF-8

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
. ./regress-common.inc
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

check()
{
	v=$($TMUX display-message -p -tfoo:0.0 \
	    '#{search_count_present}:#{search_count_current}:#{search_count}')
	[ "$v" = "$2" ] || fail "$1: expected $2, got $v"
}

x() { $TMUX send-keys -tfoo:0.0 -X "$@" || exit 1; }

$TMUX -f/dev/null new-session -d -sfoo -x40 -y10 \
    "printf 'one ab\ntwo ab\nsingle cd\nthree ab\n'; exec sleep 100" || exit 1
wait_for_text "three ab" $TMUX capture-pane -p -tfoo:0.0 || exit 1
$TMUX set -w -tfoo:0 mode-keys vi || exit 1
$TMUX copy-mode -tfoo:0.0 || exit 1

check "before a search" "::"
x search-backward ab
check "backward" "1:3:3"
x search-again
check "backward again" "1:2:3"
x search-reverse
check "reverse" "1:3:3"
x search-backward cd
check "one match" "1:1:1"
x search-backward nothing
check "no match" "1::0"
x history-top
x search-forward ab
check "forward" "1:1:3"

$TMUX resize-window -tfoo:0 -x30 || exit 1
check "after a resize" "1:1:3"

# The position indicator.
v=$($TMUX display-message -p -tfoo:0.0 '#{E:copy-mode-position-format}')
case "$v" in
*"(1 of 3 matches)"*) ;;
*) fail "position indicator: $v" ;;
esac

$TMUX set -w -tfoo:0 mode-keys emacs || exit 1
x cancel
$TMUX copy-mode -tfoo:0.0 || exit 1
x history-top
x search-forward ab
check "emacs forward" "1:1:3"
x search-again
check "emacs again" "1:2:3"
x search-forward-incremental "=cd"
check "incremental" "1:1:1"
x search-forward-incremental "=cdx"
check "incremental without a match" "1::0"

$TMUX kill-server 2>/dev/null
exit 0
