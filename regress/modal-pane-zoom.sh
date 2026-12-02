#!/bin/sh

# A modal pane (new-pane -O) and a floating pane made with -A stay above the zoom
# of a window (tmux 95a7170709 "Add a way for floating panes to stay above zoom
# (-A) flag"): the window stays zoomed while they exist, they stay on top of the
# zoomed pane, and the zoom is the same after they are closed. A plain floating
# pane still unzooms the window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	$TMUX kill-server >/dev/null 2>&1
}
fail()
{
	echo "$*" >&2
	cleanup
	exit 1
}
must_equal()
{
	got=$1
	want=$2
	what=$3
	[ "$got" = "$want" ] || fail "$what: got '$got', expected '$want'"
}
zoomed()
{
	$TMUX display-message -p '#{window_zoomed_flag}'
}
modal()
{
	$TMUX display-message -p '#{window_modal_pane}'
}
geometry()
{
	$TMUX display-message -p -t "$1" \
	    '#{pane_width}x#{pane_height}+#{pane_left}+#{pane_top}'
}

cleanup

$TMUX new-session -d -s main -x 100 -y 30 'sleep 100' || exit 1
$TMUX set -g default-command 'sleep 100'
$TMUX split-window -d || fail "split-window failed"

# Not zoomed: it stays so.
$TMUX new-pane -O || fail "new-pane -O failed"
must_equal "$(zoomed)" "0" "window zoomed by a modal pane"
$TMUX kill-pane -t "$(modal)" || fail "kill-pane failed"
must_equal "$(zoomed)" "0" "window zoomed after the modal pane"

# Zoomed: it stays zoomed while the modal pane exists and after it.
$TMUX resize-pane -Z -t %0 || fail "resize-pane -Z failed"
must_equal "$(zoomed)" "1" "window not zoomed"
$TMUX new-pane -O -t %0 -x 20 -y 8 -X 10 -Y 5 || fail "new-pane -O in a zoomed window failed"
must_equal "$(zoomed)" "1" "window not zoomed with a modal pane"
mp=$(modal)
must_equal "$($TMUX display-message -p '#{pane_id}')" "$mp" "active pane"
must_equal "$(geometry %0)" "100x30+0+0" "zoomed pane with a modal pane"
must_equal "$(geometry "$mp")" "18x6+11+6" "modal pane over the zoom"
must_equal "$($TMUX display-message -p -t %0 '#{pane_zoomed_flag}')" "1" \
	"pane_zoomed_flag"
case "$($TMUX display-message -p -t "$mp" '#{pane_flags}')" in
*A*) ;;
*) fail "no A in the flags of the modal pane" ;;
esac
$TMUX kill-pane -t "$(modal)" || fail "kill-pane failed"
must_equal "$(zoomed)" "1" "window not zoomed after the modal pane"
must_equal "$($TMUX display-message -p '#{pane_id}')" "%0" "active pane after"
must_equal "$(geometry %0)" "100x30+0+0" "zoomed pane after the modal pane"

# The window can be resized with the modal pane: the same pane stays zoomed.
$TMUX new-pane -O -t %0 -x 20 -y 8 -X 10 -Y 5 || fail "new-pane -O failed"
mp=$(modal)
$TMUX resize-window -x 90 -y 25 || fail "resize-window failed"
must_equal "$(zoomed)" "1" "window not zoomed after resize-window"
must_equal "$($TMUX display-message -p -t %0 '#{pane_zoomed_flag}')" "1" \
	"zoomed pane after resize-window"
must_equal "$($TMUX display-message -p -t "$mp" '#{pane_zoomed_flag}')" "0" \
	"modal pane zoomed after resize-window"
$TMUX kill-pane -t "$(modal)" || fail "kill-pane failed"
$TMUX resize-window -x 100 -y 30 || fail "resize-window failed"

# A modal pane that cannot be made leaves the zoom as it was.
$TMUX new-pane -O 'sleep 100' || fail "new-pane -O failed"
$TMUX new-pane -O 2>/dev/null && fail "second modal pane was made"
must_equal "$(zoomed)" "1" "zoom after a refused second modal pane"
$TMUX kill-pane -t "$(modal)" || fail "kill-pane failed"
must_equal "$(zoomed)" "1" "window not zoomed after the refused modal pane"

# A floating pane made with -A is the same, without being modal; with -d it is
# not active. Selecting it does not unzoom the window; selecting the tiled
# pane that is hidden by the zoom does.
float=$($TMUX new-pane -AdPF '#{pane_id}' -t %0 -x 20 -y 8 -X 10 -Y 5 'sleep 100') ||
	fail "new-pane -A failed"
must_equal "$(zoomed)" "1" "window not zoomed with a -A pane"
must_equal "$($TMUX display-message -p '#{pane_id}')" "%0" "active pane with -Ad"
must_equal "$(geometry "$float")" "18x6+11+6" "-A pane over the zoom"
must_equal "$(modal)" "" "-A pane is modal"
$TMUX select-pane -t "$float" || fail "select-pane failed"
must_equal "$($TMUX display-message -p '#{pane_id}')" "$float" "active -A pane"
must_equal "$(zoomed)" "1" "window not zoomed after selecting the -A pane"
$TMUX select-pane -t %0 || fail "select-pane failed"
must_equal "$(zoomed)" "1" "window not zoomed after selecting the zoomed pane"
$TMUX kill-pane -t "$float" || fail "kill-pane failed"
must_equal "$(zoomed)" "1" "window not zoomed after the -A pane was closed"
must_equal "$($TMUX display-message -p -t %0 '#{pane_zoomed_flag}')" "1" \
	"zoomed pane after the -A pane was closed"

# A floating pane without -A unzooms the window, as before.
$TMUX new-pane -d -t %0 -x 20 -y 8 'sleep 100' || fail "new-pane failed"
must_equal "$(zoomed)" "0" "window zoomed with a plain floating pane"

cleanup
exit 0
