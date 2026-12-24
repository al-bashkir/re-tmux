#!/bin/sh
# Fails on tmux 3.8 on purpose: the checks of read-only clients differ

# A read-only client does not use copy-mode -k, and a mode that it starts over
# a mode with the kill flag leaves the pane. A client that can write gets the
# result of tmux.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d /tmp/tmux-regress.XXXXXX) || exit 1
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"
. ./regress-common.inc

cleanup()
{
	stop_server $TMUX
	stop_server $TMUX2
	rm -rf "$TMP"
}
trap cleanup EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

answered()
{
	grep -Eq '^%(end|error) [0-9]+ [0-9]+ 1$' "$TMP/out"
}

# Run one command in a control client with the given flags of attach.
control()
{
	: >"$TMP/out"
	{ echo "$2"; wait_until answered; } | $TMUX -C attach $1 >"$TMP/out" 2>&1
}

panes_are()
{
	output_is "$1" $TMUX display -p -t s: '#{window_panes}'
}

mode_is()
{
	wait_for_output "$1" $TMUX display -p -t s:0.1 '#{pane_mode}' ||
	    fail "$2: the mode is not '$1'"
}

# The pane stays or goes, after its mode has started.
new_session()
{
	stop_server $TMUX
	$TMUX new-session -d -s s -x 80 -y 24 'exec cat' || exit 1
	$TMUX split-window -t s: 'exec cat' || exit 1
}

panes_mode()
{
	$TMUX display-panes -k -d 0 -t s:0.1 || fail "display-panes failed"
	mode_is panes-mode display-panes
}

new_session
control -r 'copy-mode -k -t s:0.1'
grep -q '^client is read-only$' "$TMP/out" || fail "copy-mode -k was not refused"
mode_is '' "refused copy-mode -k"
control -r 'send-keys -X -t s:0.1 cancel'
panes_are 2 || fail "copy-mode -k then cancel: the pane is gone"

new_session
panes_mode
control -r 'copy-mode -t s:0.1'
panes_are 2 || fail "copy-mode over display-panes -k: the pane is gone"
mode_is copy-mode "copy-mode over display-panes -k"
control -r 'send-keys -X -t s:0.1 cancel'
panes_are 2 || fail "copy-mode over display-panes -k then cancel: the pane is gone"

# The output of a command of a key binding opens view mode.
new_session
$TMUX bind -n F5 list-clients || exit 1
$TMUX2 new-session -d -x 80 -y 24 "$TMUX attach -r -t s" || exit 1
wait_for_clients 1 $TMUX || fail "client did not attach"
panes_mode
$TMUX2 send-keys F5 || exit 1
mode_is view-mode "list-clients over display-panes -k"
panes_are 2 || fail "view mode over display-panes -k: the pane is gone"
stop_server $TMUX2

# So does a cause of the configuration file, which the attach shows.
stop_server $TMUX
echo 'no-such-command' >"$TMP/conf"
$TEST_TMUX -LtestA$$ -f"$TMP/conf" new-session -d -s s -x 80 -y 24 'exec cat' ||
    exit 1
$TMUX split-window -t s: 'exec cat' || exit 1
panes_mode
$TMUX2 new-session -d -x 80 -y 24 "$TMUX attach -r -t s" || exit 1
wait_for_clients 1 $TMUX || fail "client did not attach"
mode_is view-mode "cause over display-panes -k"
panes_are 2 || fail "cause over display-panes -k: the pane is gone"
stop_server $TMUX2

# The flag that another client set stays on its mode, and a command of a
# read-only client that ends the mode leaves the pane.
for cmd in 'send-keys -X -t s:0.1 cancel' 'copy-mode -de -t s:0.1' \
    'send-keys -X -t s:0.1 page-down-and-cancel' \
    'send-keys -X -t s:0.1 page-down'; do
	new_session
	control '' 'copy-mode -e -k -t s:0.1'
	mode_is copy-mode "copy-mode -e -k"
	control -r "$cmd"
	mode_is '' "$cmd"
	panes_are 2 || fail "$cmd: the pane is gone"
done

# A read-only client that only moves leaves the flag for the next end.
new_session
control '' 'copy-mode -k -t s:0.1'
mode_is copy-mode "copy-mode -k"
control -r 'send-keys -X -t s:0.1 cursor-up'
mode_is copy-mode cursor-up
control '' 'send-keys -X -t s:0.1 cancel'
wait_until panes_are 1 || fail "cursor-up removed the kill flag"

# A client that can write gets what tmux does.
new_session
panes_mode
control '' 'copy-mode -t s:0.1'
wait_until panes_are 1 || fail "copy-mode over display-panes -k kept the pane"
new_session
control '' 'copy-mode -k -t s:0.1'
mode_is copy-mode "copy-mode -k"
control '' 'send-keys -X -t s:0.1 cancel'
wait_until panes_are 1 || fail "copy-mode -k then cancel kept the pane"

exit 0
