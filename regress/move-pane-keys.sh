#!/bin/sh

# The prefix keys { } are swap-pane -U / -D again, and the keys that move a
# floating pane are in the key table "move", reached by prefix g (tmux
# af35bcb64f "Restore { and } to swap-pane and for floating panes and use a
# separate key table accessed by g").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1

keys=$($TMUX list-keys -T prefix)
for want in \
	'\\{ .*swap-pane -U$' \
	'\\} .*swap-pane -D$' \
	' g .*switch-client -T move$'; do
	echo "$keys" | grep -q -- "$want" || fail "no binding: $want"
done
echo "$keys" | grep -q -- '-T prefix M-\\{' && fail "M-{ is still bound"
echo "$keys" | grep -q -- '-T prefix M-\\}' && fail "M-} is still bound"
[ "$($TMUX list-keys -N -T prefix | grep -c 'Swap the active pane with the pane')" = 2 ] ||
	fail "swap notes"
$TMUX list-keys -N -T prefix | grep -q ' g .*Move a floating pane' || fail "g note"

move=$($TMUX list-keys -T move)
for want in \
	' 1 .*move-pane -P top-left$' \
	' 2 .*move-pane -P top-right$' \
	' 3 .*move-pane -P bottom-left$' \
	' 4 .*move-pane -P bottom-right$' \
	' Up .*move-pane -P top-centre$' \
	' Down .*move-pane -P bottom-centre$' \
	' Left .*move-pane -P centre-left$' \
	' Right .*move-pane -P centre-right$' \
	' M-1 .*resize-pane -x "50%" -y "50%" .*move-pane -P top-left$' \
	' M-2 .*resize-pane -x "50%" -y "50%" .*move-pane -P top-right$' \
	' M-3 .*resize-pane -x "50%" -y "50%" .*move-pane -P bottom-left$' \
	' M-4 .*resize-pane -x "50%" -y "50%" .*move-pane -P bottom-right$' \
	' M-Up .*resize-pane -x "100%" -y "50%" .*move-pane -P top-centre$' \
	' M-Down .*resize-pane -x "100%" -y "50%" .*move-pane -P bottom-centre$' \
	' M-Left .*resize-pane -x "50%" -y "100%" .*move-pane -P centre-left$' \
	' M-Right .*resize-pane -x "50%" -y "100%" .*move-pane -P centre-right$'; do
	echo "$move" | grep -q -- "-T move  *${want# }" || fail "no move binding: $want"
done
[ "$($TMUX list-keys -N -T move | grep -c 'Move pane to')" -ge 16 ] || fail "move notes"
$TMUX list-keys -N -T move | grep -q 'and resiz' || fail "resize note"

$TMUX kill-server 2>/dev/null
exit 0
