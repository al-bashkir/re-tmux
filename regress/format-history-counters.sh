#!/bin/sh

# The formats history_added, history_collected and history_generation count the
# lines scrolled into the history of a pane, the oldest lines dropped at the
# history limit, and how often the history was cleared or reflowed (tmux
# 0530a7d89a "Add format variables for history change counters").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

F='added=#{history_added} collected=#{history_collected} generation=#{history_generation} size=#{history_size}'

# chk EXPECTED WHAT: the counters of the pane.
chk() {
	got=$($TMUX display-message -p -t s "$F")
	[ "$got" = "$1" ] || fail "$2: got '$got', expected '$1'"
}

$TMUX new -d -s s -x20 -y5 'sleep 100' || exit 1
$TMUX set -g history-limit 20 || exit 1
chk "added=0 collected=0 generation=0 size=0" "empty pane"

$TMUX new -d -s s2 -x20 -y5 \
	'i=0; while [ $i -lt 100 ]; do echo line $i; i=$((i + 1)); done; sleep 100' ||
	exit 1
i=0
while [ $i -lt 40 ]; do
	[ "$($TMUX display-message -p -t s2 '#{history_size}')" = 20 ] && break
	sleep 0.1
	i=$((i + 1))
done
F2=$($TMUX display-message -p -t s2 "$F")
[ "$F2" = "added=96 collected=76 generation=0 size=20" ] ||
	fail "after the output: got '$F2'"

$TMUX clear-history -t s2 || exit 1
F2=$($TMUX display-message -p -t s2 "$F")
[ "$F2" = "added=96 collected=76 generation=1 size=0" ] ||
	fail "after clear-history: got '$F2'"

$TMUX kill-server 2>/dev/null
exit 0
