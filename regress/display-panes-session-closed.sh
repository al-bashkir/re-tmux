#!/bin/sh

# The panes mode of display-panes outlives the session it was started in: the
# session that owns a linked window is killed while the mode is up, then the
# window is resized (the mode draws again) and a key picks a pane. The server
# runs with freed memory filled, so a read of the gone session shows.
# Fails on tmux 3.8 on purpose: C keeps a plain pointer to the session and the
# server stops (tmux fixed it after 3.8 in 5d3e0587).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d) || exit 1
TMUX_TMPDIR="$TMP"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$TMP"
}
trap cleanup EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

wait_format()
{
	target=$1
	format=$2
	want=$3

	i=0
	while [ "$i" -lt 50 ]; do
		got=$($TMUX display-message -p -t "$target" "$format" 2>/dev/null)
		[ "$got" = "$want" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	fail "$target: expected '$want' for $format, got '$got'"
}

wait_capture()
{
	i=0
	while [ "$i" -lt 50 ]; do
		$TMUX2 capture-pane -p -t out:0 2>/dev/null | grep -F -q "$1" && return 0
		sleep 0.2
		i=$((i + 1))
	done
	fail "timed out waiting for '$1' in capture"
}

MALLOC_PERTURB_=85 $TMUX new-session -d -s m -x 80 -y 24 'cat' || exit 1
$TMUX2 new-session -d -s out -x 80 -y 24 "$TMUX attach -t m" || exit 1
i=0
while [ "$i" -lt 50 ]; do
	[ "$($TMUX list-clients -F x | grep -c x)" -eq 1 ] && break
	sleep 0.2
	i=$((i + 1))
done

# Resize a shared window after the session that opened panes mode closes.
$TMUX new-window -t m: -n shared 'cat' \; \
    resize-window -x 80 -y 24 \; split-window -d 'cat' || exit 1
$TMUX new-session -d -s owner 'cat' || exit 1
$TMUX link-window -s m:shared -t owner:1 \; select-window -t owner:1 || exit 1
$TMUX set -w -t m:shared display-panes-format \
    'SHARED#{pane_index}:#{active_window_index}!' || exit 1
$TMUX display-panes -d 0 -t owner:1.0 || exit 1
wait_capture 'SHARED0:1!'
$TMUX kill-session -t owner || exit 1
$TMUX resize-window -t m:shared -x 79 -y 23 || exit 1
wait_format m:shared.0 '#{window_width}' 79
$TMUX send-keys -t m:shared.0 1 || exit 1
wait_format m:shared.0 '#{pane_in_mode}:#{pane_active}' '0:1'
wait_format m:shared.0 '#{window_zoomed_flag}' 0
$TMUX list-sessions >/dev/null || fail "the server is gone"

exit 0
