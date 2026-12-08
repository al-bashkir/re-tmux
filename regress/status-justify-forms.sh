#!/bin/sh

# The status line with status-justify left, centre, right and absolute-centre,
# and with #[align=...] in a status format (also with a window list, #[list=on],
# and with parts that do not fit): where each part is drawn, at 60 columns and
# at 10 columns (the list shows a > when the windows do not fit).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

$TMUX new-session -d -s sess -x 60 -y 5 -n w1 cat || fail "new-session failed"
$TMUX new-window -d -t sess: -n w2 cat || fail "new-window w2 failed"
$TMUX new-window -d -t sess: -n w3 cat || fail "new-window w3 failed"
$TMUX set -g status-left 'L ' || fail "set status-left failed"
$TMUX set -g status-right ' R' || fail "set status-right failed"
$TMUX set -g status-left-length 20 || fail "set status-left-length failed"
$TMUX set -g status-right-length 20 || fail "set status-right-length failed"
$TMUX set -g window-status-current-format '[#W]' || fail "set window-status-current-format failed"
$TMUX set -g window-status-format '#W' || fail "set window-status-format failed"
$TMUX2 new-session -d -s o -x 60 -y 5 "env TERM=xterm-256color $TMUX attach -t sess" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set status failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

# row: the status line (the last row of the outer pane).
row() { $TMUX2 capture-pane -p -t o | sed -n '5p'; }

# line WHAT WANT: wait (at most 5 s) until the row is WANT.
line()
{
	n=0
	while [ "$(row)" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the status line is
[$(row)]
want
[$2]"
		sleep 0.1
	done
}

# justify NAME WANT: the status-justify with the window list in the default
# format.
justify()
{
	$TMUX set -g status-justify "$1" || fail "set status-justify failed"
	line "status-justify $1" "$2"
}

# format FORMAT WANT: the first status line is the format.
format()
{
	$TMUX set -g status-format[0] "$1" || fail "set status-format failed"
	line "$1" "$2"
}

WL='#{W:#{E:window-status-format} ,#{E:window-status-current-format} }'

justify left "L [w1] w2 w3                                               R"
justify centre "L                        [w1] w2 w3                        R"
justify right "L                                               [w1] w2 w3 R"
justify absolute-centre "L                        [w1] w2 w3                        R"
$TMUX set -g status-justify left || fail "set status-justify failed"

# The parts of a format with #[align=...].
format '#[align=left]LEFT#[align=centre]MID#[align=right]RIGHT' \
	"LEFT                        MID                        RIGHT"
format '#[align=right]RIGHT#[align=left]LEFT' \
	"LEFT                                                   RIGHT"
format '#[align=centre]CENTRE' \
	"                           CENTRE"
format '#[align=right]RIGHT' \
	"                                                       RIGHT"
format '#[align=absolute-centre]ABS' \
	"                            ABS"
format 'a#[align=centre]b#[align=absolute-centre]ABS#[align=right]c' \
	"a                           ABS                            c"
format "#[align=left]#{T:status-left}#[align=centre]$WL#[align=right]#{T:status-right}" \
	"L                        [w1] w2 w3                        R"
format "#[align=centre,fg=red]$WL" \
	"                         [w1] w2 w3"
format '#[align=right,fg=red]x#[align=left]y#[align=right]z' \
	"y                                                         xz"
format '#[align=absolute-centre]AB#[align=right]RR#[align=left]LL' \
	"LL                           AB                           RR"

# A window list in a part: the part is the list.
format "#[align=right]#[list=on]$WL#[nolist]#[align=left]x" \
	"x                                                [w1] w2 w3"
format '#[align=right]#[list=on]L1 L2 L3#[nolist]' \
	"                                                    L1 L2 L3"

# Parts that do not fit are cut.
format '#[align=left]LL#[align=absolute-centre]AB#[align=right]RRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' \
	"LLRRRRRRRRRRRRRRRRRRRRRRRRRRRABRRRRRRRRRRRRRRRRRRRRRRRRRRRRR"
format '#[align=left]LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL#[align=absolute-centre]ABABABAB#[align=right]RRRR' \
	"LLLLLLLLLLLLLLLLLLLLLLLLLLABABABABLLLL                  RRRR"

# The terminal is 10 columns wide: the window list keeps the current window and
# shows > for the windows that do not fit.
$TMUX2 resize-window -t o -x 10 -y 5 || fail "resize-window failed"
$TMUX set -gu status-format || fail "unset status-format failed"
justify left "L [w1] > R"
justify centre "L [w1] > R"
justify right "L [w1] > R"
justify absolute-centre "[w1] w2 w3"
$TMUX set -g status-justify left || fail "set status-justify failed"
format "#[align=centre]#[list=on]$WL#[nolist]" "[w1] w2 w3"
format "#[align=right]#[list=on]$WL#[nolist]" "[w1] w2 w3"
format "#[align=absolute-centre]#[list=on]$WL#[nolist]" "[w1] w2 w3"
format "#[align=left]L#[align=centre]#[list=on]$WL#[nolist]#[align=right]R" "Lw1] w2 wR"

exit 0
