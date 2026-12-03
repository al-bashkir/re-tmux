#!/bin/sh

# display-popup, when the client already has a popup, changes that popup (the
# title, border lines and flags) instead of doing nothing. -N clears the flags.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
screen() { $TMUX capturep -p; }

$TMUX2 new -d -x40 -y10 'sleep 100' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX new -d -x40 -y10 "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
sleep 1
c=$($TMUX2 list-clients -F '#{client_name}')

$TMUX2 display-popup -c "$c" -T first -w 20 -h 5 'sleep 100' >/dev/null 2>&1 &
sleep 1
screen | grep -q 'first' || fail "no popup: $(screen)"

# A popup is there: this changes the title.
$TMUX2 display-popup -c "$c" -T second || fail "modify title"
sleep 1
screen | grep -q 'second' || fail "title not changed: $(screen)"
screen | grep -q 'first' && fail "old title: $(screen)"

# Another border.
screen | grep -q '┌' || fail "no single border: $(screen)"
$TMUX2 display-popup -c "$c" -b double -T third || fail "modify border"
sleep 1
screen | grep -q '╔' || fail "border not changed: $(screen)"
screen | grep -q 'third' || fail "title lost: $(screen)"

# No border: the popup is bigger inside and the title is not drawn.
$TMUX2 display-popup -c "$c" -B || fail "modify no border"
sleep 1
screen | grep -q '╔' && fail "border not removed: $(screen)"
screen | grep -q 'third' && fail "title with no border: $(screen)"

# The popup is the same one: there is one overlay and it is closed once.
$TMUX2 display-popup -c "$c" -C || fail "close"
sleep 1
screen | grep -q '╔' && fail "popup not closed: $(screen)"

# Flags: a popup without -E stays when its command exits, and -E in a later
# command makes it close. Without -E or -k the flags are not changed.
$TMUX2 display-popup -c "$c" -T t1 -w 20 -h 5 'sleep 2' >/dev/null 2>&1 &
sleep 1
$TMUX2 display-popup -c "$c" -T t1 -E || fail "modify -E"
sleep 3
screen | grep -q 't1' && fail "popup open after exit with -E: $(screen)"

$TMUX2 display-popup -c "$c" -T t2 -E -w 20 -h 5 'sleep 2' >/dev/null 2>&1 &
sleep 1
$TMUX2 display-popup -c "$c" -T t2 || fail "modify no flags"
sleep 3
screen | grep -q 't2' && fail "flags changed without -N: $(screen)"

# -N clears the flags.
$TMUX2 display-popup -c "$c" -T t3 -E -w 20 -h 5 'sleep 2' >/dev/null 2>&1 &
sleep 1
$TMUX2 display-popup -c "$c" -T t3 -N || fail "modify -N"
sleep 3
screen | grep -q 't3' || fail "popup closed after exit with -N: $(screen)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
