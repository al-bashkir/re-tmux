#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @persist.
#
# With @persist on, a window with many small panes comes back with all of them: the layout, the
# zoom, the active pane and the title of each pane are the same. The second check has separate
# pane borders in a version with the option pane-border-type (-q: no error without it).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f $D/conf -Ltest"
. ./regress-common.inc

XDG_STATE_HOME="$D/state"
RETMUX_TEST_PERSIST_MS=200
HOME="$D/home"
ZDOTDIR="$D/home"
export XDG_STATE_HOME RETMUX_TEST_PERSIST_MS HOME ZDOTDIR
mkdir "$D/home" || exit 1

clean_state()
{
	for k in "$D"/state/retmux/*; do
		rm -f "$k"/text/* "$k"/snapshots/* "$k"/state.json "$k"/state.json.tmp
		rmdir "$k/text" "$k/snapshots" "$k" 2>/dev/null
	done
}
cleanup()
{
	stop_server $TMUX
	clean_state
	rmdir "$D/state/retmux" "$D/state" 2>/dev/null
	rm -f "$D/conf"
	rmdir "$D/home" "$D"
}
fail() { echo "$1" >&2; cleanup; exit 1; }

# saved LAYOUT TITLE: does the state file have the layout and the title? A " is \u0022 in its
# strings.
saved()
{
	text=$(printf %s "$1" | sed 's/"/\\u0022/g')
	grep -qF -- "$text" "$D"/state/retmux/*/state.json 2>/dev/null &&
		grep -qF -- "\"$2\"" "$D"/state/retmux/*/state.json
}

# window: what must be the same after the restart.
window()
{
	$TMUX display-message -p -t many: \
	    '#{window_panes} panes, zoomed #{window_zoomed_flag}, #{window_layout}'
	$TMUX list-panes -t many: -F '#{pane_index} #{pane_id} #{pane_title} #{pane_active}'
}

# check TYPE PANES LAYOUT: save a window with PANES panes in 80x24, and start the server again.
check()
{
	name="$1 $2 $3"
	printf 'set -g @persist on\nset -gq pane-border-type %s\n' "$1" >"$D/conf"
	$TMUX new-session -d -s many -x 80 -y 24 'exec sleep 600' || fail "$name: no server"
	$TMUX select-pane -t many:0.0 -T title-0 || fail "$name: no title"
	n=1
	while [ $n -lt "$2" ]; do
		$TMUX select-layout -t many: tiled || fail "$name: select-layout failed"
		# The last pane: the panes then have their IDs in the order of the restore.
		$TMUX split-window -d -t "many:0.$((n - 1))" 'exec sleep 600' ||
			fail "$name: no space for pane $n"
		$TMUX select-pane -t "many:0.$n" -T "title-$n" || fail "$name: no title $n"
		n=$((n + 1))
	done
	$TMUX select-pane -t "many:0.$((n - 2))" || fail "$name: select-pane failed"
	$TMUX select-layout -t many: "$3" || fail "$name: select-layout $3 failed"
	layout=$($TMUX display-message -p -t many: '#{window_layout}')
	i=0
	until saved "$layout" "title-$((n - 1))"; do
		i=$((i + 1))
		[ $i -lt 100 ] || fail "$name: the window is not saved"
		sleep 0.1
	done
	want=$(window)
	stop_server $TMUX

	$TMUX new-session -d -s probe -x 80 -y 24 'exec sleep 600' ||
		fail "$name: the server does not start with the saved state"
	got=$(window)
	[ "$got" = "$want" ] || fail "$name: the window is
$got
expected
$want"
	stop_server $TMUX
	clean_state
}

check joined 12 main-vertical
check separate 10 tiled
check joined 20 even-horizontal

cleanup
exit 0
