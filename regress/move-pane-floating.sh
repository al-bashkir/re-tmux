#!/bin/sh

. ./regress-common.inc

# move-pane moves a floating pane (tmux aa2fd3a151, 19393e13db, 56779f9542 and
# 654758e622): -U -D -L -R move it by a number of cells (1 if omitted), -X -Y
# put it at a position, -P puts it at a place (top-left, centre, ...) or in the
# Z order (front, back, forward, backward and the loops), -z puts it at a Z
# index. A tiled pane is refused. Without these flags move-pane still moves a
# pane to another place in the layout like join-pane. The border model of
# floating cells differs between 3.7 and 3.8, so the script compares positions
# with the position before where the border would matter.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX new-pane -d -x 30 -y 10 -X 20 -Y 6 'sleep 100' || fail "new-pane"

# pos PANE: left and top.
pos() { $TMUX list-panes -F "#{pane_id} #{pane_left} #{pane_top}" | grep "^$1 " | cut -d' ' -f2-; }
# chk ARGS DX DY: the position changes by these amounts.
chk() {
	a=$1
	set -- $2 $3 $(pos %1)
	$TMUX move-pane -t %1 $a || fail "move-pane $a failed"
	after=$(pos %1)
	want="$(($3 + $1)) $(($4 + $2))"
	[ "$after" = "$want" ] || fail "move-pane $a: became '$after', want '$want'"
}

chk '-R' 1 0
chk '-R 4' 4 0
chk '-L 3' -3 0
chk '-L' -1 0
chk '-D 2' 0 2
chk '-U 2' 0 -2
chk '-U' 0 -1
chk '-R 2 -D 3' 2 3
chk '-L -2' 2 0
chk '-U -1' 0 1

# -X and -Y put the pane at a place: a second call moves it by the difference.
$TMUX move-pane -t %1 -X 10 -Y 3 || fail "-X -Y"
a=$(pos %1)
$TMUX move-pane -t %1 -X 25 -Y 8 || fail "-X -Y again"
b=$(pos %1)
set -- $a $b
[ "$(($3 - $1)) $(($4 - $2))" = "15 5" ] || fail "-X -Y: '$a' became '$b'"
# Only one of them.
$TMUX move-pane -t %1 -X 30 || fail "-X"
set -- $b $(pos %1)
[ "$(($3 - $1)) $(($4 - $2))" = "5 0" ] || fail "-X only: '$b' became '$(pos %1)'"
# A percentage, and then flags.
$TMUX move-pane -t %1 -X 0 -Y 0 || fail "-X 0 -Y 0"
a=$(pos %1)
$TMUX move-pane -t %1 -X 50% || fail "-X 50%"
$TMUX move-pane -t %1 -X 0 || fail "-X 0"
[ "$(pos %1)" = "$a" ] || fail "-X 0: not back"

# -P: the corners are one cell from the window edge, the centre is in the middle.
w=$($TMUX list-panes -F "#{pane_id} #{pane_width} #{pane_height}" | grep '^%1 ' | cut -d' ' -f2,3)
pw=${w% *}
ph=${w#* }
$TMUX move-pane -t %1 -P top-left || fail "-P top-left"
[ "$(pos %1)" = "1 1" ] || fail "top-left: '$(pos %1)'"
$TMUX move-pane -t %1 -P top-right || fail "-P top-right"
[ "$(pos %1)" = "$((80 - pw - 1)) 1" ] || fail "top-right: '$(pos %1)'"
$TMUX move-pane -t %1 -P bottom-left || fail "-P bottom-left"
[ "$(pos %1)" = "1 $((24 - ph - 1))" ] || fail "bottom-left: '$(pos %1)'"
$TMUX move-pane -t %1 -P bottom-right || fail "-P bottom-right"
[ "$(pos %1)" = "$((80 - pw - 1)) $((24 - ph - 1))" ] || fail "bottom-right: '$(pos %1)'"
$TMUX move-pane -t %1 -P centre || fail "-P centre"
[ "$(pos %1)" = "$(((80 - pw) / 2)) $(((24 - ph) / 2))" ] || fail "centre: '$(pos %1)'"
$TMUX move-pane -t %1 -P center || fail "-P center"
[ "$(pos %1)" = "$(((80 - pw) / 2)) $(((24 - ph) / 2))" ] || fail "center: '$(pos %1)'"
$TMUX move-pane -t %1 -P top-centre || fail "-P top-centre"
[ "$(pos %1)" = "$(((80 - pw) / 2)) 1" ] || fail "top-centre: '$(pos %1)'"
$TMUX move-pane -t %1 -P centre-left || fail "-P centre-left"
[ "$(pos %1)" = "1 $(((24 - ph) / 2))" ] || fail "centre-left: '$(pos %1)'"
$TMUX move-pane -t %1 -P centre-right || fail "-P centre-right"
[ "$(pos %1)" = "$((80 - pw - 1)) $(((24 - ph) / 2))" ] || fail "centre-right: '$(pos %1)'"
$TMUX move-pane -t %1 -P bottom-centre || fail "-P bottom-centre"
[ "$(pos %1)" = "$(((80 - pw) / 2)) $((24 - ph - 1))" ] || fail "bottom-centre: '$(pos %1)'"
$TMUX move-pane -t %1 -P top-left-centre || fail "-P top-left-centre"
[ "$(pos %1)" = "$((80 / 4 - pw / 2)) $((24 / 4 - ph / 2))" ] || fail "top-left-centre: '$(pos %1)'"
$TMUX move-pane -t %1 -P bottom-right-centre || fail "-P bottom-right-centre"
[ "$(pos %1)" = "$((3 * 80 / 4 - pw / 2)) $((3 * 24 / 4 - ph / 2))" ] || fail "bottom-right-centre: '$(pos %1)'"

# The place is also given to the layout-changed hook.
$TMUX set-hook window-layout-changed 'set -g @changed yes' || fail "hook"
$TMUX set -g @changed no
$TMUX move-pane -t %1 -P top-left || fail "-P top-left (hook)"
sleep 0.5
[ "$($TMUX show -gv @changed)" = yes ] || fail "no window-layout-changed after -P"
$TMUX set-hook -u window-layout-changed

# Errors.
err=$($TMUX move-pane -t %1 -P nowhere 2>&1) && fail "-P nowhere: no error"
[ "$err" = "unknown position: nowhere" ] || fail "-P nowhere: '$err'"
err=$($TMUX move-pane -t %1 -z x 2>&1) && fail "-z x: no error"
case "$err" in "z-index "*) ;; *) fail "-z x: '$err'" ;; esac
err=$($TMUX move-pane -t %1 -U x 2>&1) && fail "-U x: no error"
case "$err" in "offset "*) ;; *) fail "-U x: '$err'" ;; esac
err=$($TMUX move-pane -t %1 -X x 2>&1) && fail "-X x: no error"
case "$err" in "position "*) ;; *) fail "-X x: '$err'" ;; esac
err=$($TMUX move-pane -t %1 -X 5000 2>&1) && fail "-X 5000: no error"
case "$err" in "position "*) ;; *) fail "-X 5000: '$err'" ;; esac
for a in '-U 1' '-X 1' '-P top-left' '-z 0'; do
	err=$($TMUX move-pane -t %0 $a 2>&1) && fail "tiled pane $a: no error"
	[ "$err" = "pane is not floating" ] || fail "tiled pane $a: '$err'"
done

# The Z order. The first pane in the list is in front; the tiled pane is last.
$TMUX new-pane -d 'sleep 100' || fail "new-pane 2"
$TMUX new-pane -d 'sleep 100' || fail "new-pane 3"
order() { $TMUX list-panes -F "#{pane_z} #{pane_id}" | sort -n | awk '{printf "%s ", $2}'; }
zchk() {
	$TMUX move-pane -t $1 $2 || fail "move-pane $2 on $1 failed"
	[ "$(order)" = "$3 " ] || fail "move-pane $2 on $1: '$(order)', want '$3 '"
}
[ "$(order)" = "%3 %2 %1 %0 " ] || fail "start order '$(order)'"
zchk %3 '-P back' '%2 %1 %3 %0'
zchk %3 '-P front' '%3 %2 %1 %0'
zchk %1 '-P forward' '%3 %1 %2 %0'
zchk %3 '-P backward' '%1 %3 %2 %0'
zchk %1 '-P forward-loop' '%3 %2 %1 %0'
zchk %1 '-P backward-loop' '%1 %3 %2 %0'
zchk %3 '-P forward-loop' '%3 %1 %2 %0'
zchk %2 '-P backward-loop' '%2 %3 %1 %0'
zchk %2 '-P backward' '%3 %2 %1 %0'
zchk %3 '-P forward' '%3 %2 %1 %0'
zchk %1 '-P backward' '%3 %2 %1 %0'
zchk %1 '-z 0' '%1 %3 %2 %0'
zchk %1 '-z 1' '%3 %1 %2 %0'
zchk %3 '-z 2' '%1 %2 %3 %0'
zchk %1 '-z 99' '%2 %3 %1 %0'

# Without these flags move-pane is join-pane.
stop_server $TMUX
sleep 1
$TMUX new -d -x80 -y24 'sleep 100' || fail "new 2"
$TMUX splitw -d 'sleep 100' || fail "splitw"
$TMUX neww -d 'sleep 100' || fail "neww"
$TMUX move-pane -s :1.0 -t :0.0 || fail "move-pane join"
[ "$($TMUX list-panes -t :0 | wc -l | tr -d ' ')" = 3 ] || fail "move-pane join: not 3 panes"

$TMUX kill-server 2>/dev/null
exit 0
