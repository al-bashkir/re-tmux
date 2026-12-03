#!/bin/sh

# An argument that starts with - and then a letter or another - is not the
# value of an optional-value flag (-D -L -R -U of resize-pane; tmux dd2fef6673):
# "resize-pane -D -t %0" resizes by one, and the old syntax "resize-pane -U -- 3"
# takes the 3 as the count. A negative number is still the value of the flag.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# height PANE: the height of the pane.
height() { $TMUX display-message -p -t "$1" '#{pane_height}'; }

$TMUX -f/dev/null new -d -x80 -y40 -s main || exit 1
$TMUX set -g pane-border-status off || exit 1
$TMUX splitw -v || exit 1
$TMUX selectp -t %0 || exit 1

h=$(height %0)

# A flag after the optional-value flag: the flag has no value, so it is 1.
$TMUX resize-pane -D -t %0 || fail "-D -t: error"
[ "$(height %0)" = $((h + 1)) ] || fail "-D -t: not 1 row more"
h=$((h + 1))

$TMUX resize-pane -t %0 -U -D || fail "-U -D: error"
# -U is applied before -D: net 0.
[ "$(height %0)" = "$h" ] || fail "-U -D: height changed"

# The old syntax: the count is an argument after --.
$TMUX resize-pane -t %0 -U -- 3 || fail "-U -- 3: error"
[ "$(height %0)" = $((h - 3)) ] || fail "-U -- 3: not 3 rows less"
h=$((h - 3))

$TMUX resize-pane -t %0 -D -- 2 || fail "-D -- 2: error"
[ "$(height %0)" = $((h + 2)) ] || fail "-D -- 2: not 2 rows more"
h=$((h + 2))

# A negative number is the value of the flag.
$TMUX resize-pane -t %0 -D -2 || fail "-D -2: error"
[ "$(height %0)" = $((h - 2)) ] || fail "-D -2: not 2 rows less"
h=$((h - 2))

# The value can still be given as one word or as the next argument.
$TMUX resize-pane -t %0 -D 4 || fail "-D 4: error"
[ "$(height %0)" = $((h + 4)) ] || fail "-D 4: not 4 rows more"
$TMUX resize-pane -t %0 -D3 || fail "-D3: error"

$TMUX kill-server 2>/dev/null
exit 0
