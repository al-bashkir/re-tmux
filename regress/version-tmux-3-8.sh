#!/bin/sh

# tmux-rs reports the tmux version it matches: -V, #{version}, the
# TERM_PROGRAM_VERSION of a pane and the XTVERSION reply all say 3.8, so
# plugins and scripts that check the version work as with tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
trap "rm -f $TMP $TMP.x" 0 1 15
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

[ "$($TEST_TMUX -V)" = "tmux 3.8" ] || fail "-V: $($TEST_TMUX -V)"

$TMUX new -d -x80 -y24 "printf %s \"\$TERM_PROGRAM_VERSION\" >$TMP; sleep 100" || exit 1
[ "$($TMUX display -p '#{version}')" = 3.8 ] || fail "#{version}: $($TMUX display -p '#{version}')"
sleep 0.5
[ "$(cat $TMP)" = 3.8 ] || fail "TERM_PROGRAM_VERSION: $(cat $TMP)"

# XTVERSION (CSI > q) is answered by tmux with DCS > | tmux VERSION ST.
$TMUX new-window -d "stty raw -echo; printf '\033[>q'; head -c 14 >$TMP.x"
sleep 1
reply=$(od -An -c $TMP.x | tr -d ' \n')
[ "$reply" = '033P>|tmux3.8033\' ] || fail "XTVERSION: $reply"

$TMUX kill-server 2>/dev/null
exit 0
