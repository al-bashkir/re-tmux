#!/bin/sh

# The style link=URI makes the text that follows a hyperlink, and nolink (or
# link= with no URI) ends it (tmux bcd54d12d8). The URI is written to a client
# that has the hyperlinks feature as an OSC 8 sequence. A style with a link is
# printed back with the link.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" 0 1 15
fail() { echo "$1"; exit 1; }
ESC=$(printf '\033')

$TMUX new -d -x80 -y10 -s main 'sleep 100' || exit 1
$TMUX set -g status-left-length 60 || exit 1
$TMUX set -g status-left '#[link=https://a.example/x]AAA#[nolink]BBB#[link=https://c.example]CCC#[link=]DDD' || exit 1
$TMUX2 new -d -x80 -y10 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -T hyperlinks attach" || fail "no outer client"
sleep 1
# Draw the status line again with the output of the client in a file.
$TMUX2 pipe-pane -O "cat >$OUT" || exit 1
sleep 0.5
$TMUX set -g status-left '#[link=https://a.example/x]AAA#[nolink]BBB#[link=https://c.example]CCC#[link=]DDD ' || exit 1
$TMUX refresh-client -S
sleep 1.5

# The text of each link follows its OSC 8 start; the text after nolink and after
# link= follows an OSC 8 end (an empty URI). Line ends are not part of the text.
tr -d '\r\n' <"$OUT" >"$OUT.text"
grep -aq "${ESC}\]8;[^;]*;https://a.example/x${ESC}\\\\AAA${ESC}\]8;;${ESC}\\\\BBB" "$OUT.text" ||
	fail "no link on AAA that ends before BBB"
grep -aq "${ESC}\]8;[^;]*;https://c.example${ESC}\\\\CCC${ESC}\]8;;${ESC}\\\\DDD" "$OUT.text" ||
	fail "no link on CCC that ends before DDD"
rm -f "$OUT.text"

# The link is part of the string of a style.
$TMUX set -g status-style 'bg=red,link=https://d.example' || fail "style with a link is not valid"
$TMUX set -g status-style 'bg=red,nolink' || fail "style with nolink is not valid"
$TMUX set -g status-style 'bg=red,link=' || fail "style with an empty link is not valid"

exit 0
