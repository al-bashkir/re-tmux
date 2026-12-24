#!/bin/sh
# Fails on tmux 3.8 on purpose: the rows of the feature table differ.

# choose-client -i (and the i key in the mode) shows a summary of the terminal
# of the client instead of the preview of its window (tmux bf187170b1). The
# title of the box says which view it is: (view: preview) or (view: info).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# count text: how many lines of the outer screen hold the text.
count() { $TMUX2 capture-pane -p -t a | grep -c "$1"; }

$TMUX new -d -x100 -y80 -s main 'printf AAAA; cat' || exit 1
$TMUX set -g status off || exit 1
$TMUX splitw -l 70 'printf BBBB; cat' || exit 1
$TMUX2 new -d -x100 -y80 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# The default view is the preview.
$TMUX choose-client -t %1 || exit 1
sleep 1
[ "$(count 'view: preview')" = 1 ] || fail "default: not the preview view"
[ "$(count 'Terminal Type')" = 0 ] || fail "default: info shown"
# BBBB, from the active pane %1 (which holds the mode), is in the preview.
[ "$(count BBBB)" = 1 ] || fail "default: no preview of %1"

# The i key shows the info and then the preview again.
$TMUX send-keys -t %1 i
sleep 1
[ "$(count 'view: info')" = 1 ] || fail "i: not the info view"
for text in 'Client Name' 'Terminal Type' 'TERM ' 'Bytes Written' 'Features' 'escape-time'; do
	[ "$(count "$text")" -ge 1 ] || fail "i: no '$text'"
done
[ "$(count 'TERM .*xterm-256color')" = 1 ] || fail "i: no TERM value"
[ "$(count BBBB)" = 0 ] || fail "i: preview shown"
# The rows of the feature table.
[ "$(count 'extkeys.*focus')" = 0 ] || fail "i: focus on the clipboard row"
for text in 'focus  *hyperlinks  *ignorefkeys  *imagescroll' \
    'kittygraphics  *margins  *mouse  *osc7' \
    'overline  *programstatus  *progressbar  *rectfill' \
    'sixel  *strikethrough  *sync  *title' 'usstyle  *utf8'; do
	[ "$(count "$text")" = 1 ] || fail "i: no row '$text'"
done
$TMUX send-keys -t %1 i
sleep 1
[ "$(count 'view: preview')" = 1 ] || fail "i again: not the preview view"
[ "$(count BBBB)" = 1 ] || fail "i again: no preview"
$TMUX send-keys -t %1 q
sleep 0.5

# -i starts in the info view.
$TMUX choose-client -i -t %1 || exit 1
sleep 1
[ "$(count 'view: info')" = 1 ] || fail "-i: not the info view"
[ "$(count 'Client Name')" -ge 1 ] || fail "-i: no client name"
$TMUX send-keys -t %1 q
sleep 0.5

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
