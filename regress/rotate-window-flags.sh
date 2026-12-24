#!/bin/sh
# Fails on tmux 3.8 on purpose: a floating pane takes part in the rotation there.

# rotate-window: -U (the default) moves each pane to the place of the next
# one, -D to the place of the previous one (the places keep their sizes, so
# the titles move through the places), and the pane after (-U) or before (-D)
# the old active pane becomes the active pane. -Z keeps a zoomed window
# zoomed, and a rotate without -Z unzooms it. A window with one pane stays as
# it is, -t names another window, a floating pane keeps its place,
# and a bad target or argument gives the error of the command.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# check TARGET WANT: the panes of the window with their index, title, active
# flag and place and size.
check()
{
	got=$($TMUX list-panes -t "$1" \
		-F '#{pane_index}:#{pane_title}:#{pane_active}:#{pane_left},#{pane_top}:#{pane_width}x#{pane_height}' |
		tr '\n' ' ') || fail "list-panes '$1' failed"
	[ "$got" = "$2" ] || fail "panes of '$1': got '$got', want '$2'"
}

# titles TARGET: the panes of the window with their titles and the active
# flag, in the list order.
titles()
{
	$TMUX list-panes -t "$1" -F '#{pane_index}:#{pane_title}:#{pane_active}' |
		tr '\n' ' ' || fail "list-panes '$1' failed"
}

# settitles TARGET: give the panes the titles title0, title1 and so on.
settitles()
{
	i=0
	for p in $($TMUX list-panes -t "$1" -F '#{pane_id}'); do
		$TMUX select-pane -t "$p" -T "title$i" ||
			fail "select-pane -T failed"
		i=$((i + 1))
	done
}

$TMUX new-session -d -x 80 -y 24 -s t sleep 100 || fail "new-session failed"
for i in 1 2 3; do
	$TMUX split-window -t t:0 sleep 100 || fail "split-window failed"
done
$TMUX select-layout -t t:0 tiled || fail "select-layout failed"
settitles t:0

check t:0 '0:title0:0:0,0:39x11 1:title1:0:40,0:40x11 2:title2:0:0,12:39x12 3:title3:1:40,12:40x12 '

# -U: the titles move to the place before, and the first one to the end.
$TMUX rotate-window -U -t t:0 || fail "rotate-window -U failed"
check t:0 '0:title1:0:0,0:39x11 1:title2:0:40,0:40x11 2:title3:0:0,12:39x12 3:title0:1:40,12:40x12 '

# -D undoes it.
$TMUX rotate-window -D -t t:0 || fail "rotate-window -D failed"
check t:0 '0:title0:0:0,0:39x11 1:title1:0:40,0:40x11 2:title2:0:0,12:39x12 3:title3:1:40,12:40x12 '

# -D from the first place: the last title goes to the front.
$TMUX rotate-window -D -t t:0 || fail "rotate-window -D failed"
check t:0 '0:title3:0:0,0:39x11 1:title0:0:40,0:40x11 2:title1:0:0,12:39x12 3:title2:1:40,12:40x12 '
$TMUX rotate-window -U -t t:0 || fail "rotate-window -U failed"

# Without a flag it is -U, and the active pane is the next one after the old
# active pane.
$TMUX select-pane -t t:0.2 || fail "select-pane failed"
check t:0 '0:title0:0:0,0:39x11 1:title1:0:40,0:40x11 2:title2:1:0,12:39x12 3:title3:0:40,12:40x12 '
$TMUX rotate-window -t t:0 || fail "rotate-window failed"
check t:0 '0:title1:0:0,0:39x11 1:title2:0:40,0:40x11 2:title3:1:0,12:39x12 3:title0:0:40,12:40x12 '
$TMUX rotate-window -D -t t:0 || fail "rotate-window -D failed"
check t:0 '0:title0:0:0,0:39x11 1:title1:0:40,0:40x11 2:title2:1:0,12:39x12 3:title3:0:40,12:40x12 '

# A zoomed window: a rotate without -Z leaves it unzoomed, with -Z it stays
# zoomed (also with -D).
$TMUX resize-pane -Z -t t:0.1 || fail "resize-pane -Z failed"
z=$($TMUX display-message -p -t t:0 '#{window_zoomed_flag}')
[ "$z" = 1 ] || fail "the window is not zoomed: '$z'"
$TMUX rotate-window -Z -t t:0 || fail "rotate-window -Z failed"
z=$($TMUX display-message -p -t t:0 '#{window_zoomed_flag}')
[ "$z" = 1 ] || fail "rotate-window -Z unzoomed the window: '$z'"
$TMUX rotate-window -DZ -t t:0 || fail "rotate-window -DZ failed"
z=$($TMUX display-message -p -t t:0 '#{window_zoomed_flag}')
[ "$z" = 1 ] || fail "rotate-window -DZ unzoomed the window: '$z'"
$TMUX rotate-window -t t:0 || fail "rotate-window failed"
z=$($TMUX display-message -p -t t:0 '#{window_zoomed_flag}')
[ "$z" = 0 ] || fail "rotate-window did not unzoom the window: '$z'"
check t:0 '0:title1:0:0,0:39x11 1:title2:1:40,0:40x11 2:title3:0:0,12:39x12 3:title0:0:40,12:40x12 '

# Another window: the target window rotates, the current one does not.
$TMUX new-window -d -t t:1 sleep 100 || fail "new-window failed"
$TMUX split-window -d -t t:1 sleep 100 || fail "split-window failed"
settitles t:1
want0=$(titles t:0)
want1=$(titles t:1)
[ "$want1" = '0:title0:1 1:title1:0 ' ] || fail "window 1: '$want1'"
$TMUX rotate-window -t t:1 || fail "rotate-window -t t:1 failed"
[ "$(titles t:0)" = "$want0" ] || fail "window 0 changed: '$(titles t:0)'"
[ "$(titles t:1)" = '0:title1:1 1:title0:0 ' ] ||
	fail "window 1: '$(titles t:1)'"

# One pane: nothing changes, and it is not an error.
$TMUX new-window -d -t t:2 sleep 100 || fail "new-window failed"
$TMUX select-pane -t t:2 -T single || fail "select-pane failed"
$TMUX rotate-window -t t:2 || fail "rotate-window of one pane failed"
$TMUX rotate-window -D -t t:2 || fail "rotate-window -D of one pane failed"
[ "$(titles t:2)" = '0:single:1 ' ] || fail "window 2: '$(titles t:2)'"

# A floating pane keeps its place: only the tiled panes rotate.
$TMUX new-pane -t t:0 sleep 100 || fail "new-pane failed"
$TMUX select-pane -t t:0.4 -T float || fail "select-pane -T failed"
$TMUX select-pane -t t:0.0 || fail "select-pane failed"
f=$($TMUX list-panes -t t:0 -F '#{pane_floating_flag}' | tr '\n' ' ')
[ "$f" = '0 0 0 0 1 ' ] || fail "floating flags: '$f'"
$TMUX rotate-window -t t:0 || fail "rotate-window with a floating pane failed"
got=$(titles t:0)
[ "$got" = '0:title2:1 1:title3:0 2:title0:0 3:title1:0 4:float:0 ' ] ||
	fail "titles after the rotate with a floating pane: '$got'"
f=$($TMUX list-panes -t t:0 -F '#{pane_floating_flag}' | tr '\n' ' ')
[ "$f" = '0 0 0 0 1 ' ] || fail "floating flags after the rotate: '$f'"

# An active floating pane stays active and in front.
$TMUX select-pane -t t:0.4 || fail "select-pane failed"
$TMUX rotate-window -D -t t:0 || fail "rotate-window -D failed"
got=$(titles t:0)
[ "$got" = '0:title1:0 1:title2:0 2:title3:0 3:title0:0 4:float:1 ' ] ||
	fail "titles after the rotate of an active floating pane: '$got'"
z=$($TMUX display-message -p -t t:0.4 '#{pane_z}')
[ "$z" = 0 ] || fail "the floating pane is not in front: '$z'"

# Errors.
got=$($TMUX rotate-window -t nowin 2>&1)
[ "$got" = "can't find window: nowin" ] || fail "bad target: '$got'"
got=$($TMUX rotate-window -x 2>&1)
[ "$got" = "command rotate-window: unknown flag -x" ] ||
	fail "bad flag: '$got'"
got=$($TMUX rotate-window extra 2>&1)
[ "$got" = "command rotate-window: too many arguments (need at most 0)" ] ||
	fail "extra argument: '$got'"
if $TMUX rotate-window -t nowin 2>/dev/null; then
	fail "rotate-window of a missing window did not fail"
fi

exit 0
