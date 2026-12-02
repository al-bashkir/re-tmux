#!/bin/sh

# The default key bindings of switch-mode: prefix Tab is the list of windows
# and prefix BTab the list of sessions. Each opens a floating pane at the
# bottom for the list, which goes away with the mode.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR=$DIR
export TMUX_TMPDIR
INNER="$TEST_TMUX -LtestI$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestO$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	$OUTER kill-server 2>/dev/null
	$INNER kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

capture()
{
	$OUTER capture-pane -p -t outer:0.0 2>/dev/null
}

wait_capture()
{
	marker=$1
	i=0
	while [ "$i" -lt 50 ]; do
		captured=$(capture)
		printf '%s\n' "$captured" | grep -Fq "$marker" && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "timed out waiting for '$marker'"
}

wait_format()
{
	target=$1
	format=$2
	want=$3
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($INNER display-message -p -t "$target" "$format" \
		    2>/dev/null)
		[ "$got" = "$want" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "$target format $format is '$got', expected '$want'"
}

wait_client_session()
{
	want=$1
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($INNER list-clients -F '#{client_session}' 2>/dev/null)
		[ "$got" = "$want" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "client session is '$got', expected '$want'"
}

$INNER new-session -d -s alpha -n main -x70 -y18 'exec sleep 100' || exit 1
$INNER split-window -d -h -t alpha:main 'exec sleep 100' || exit 1
$INNER new-window -d -t alpha: -n pick-one 'exec sleep 100' || exit 1
$INNER new-session -d -s bravo -n pick-two -x70 -y18 'exec sleep 100' ||
	exit 1
$INNER new-session -d -s charlie -n last -x70 -y18 'exec sleep 100' || exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -g window-size manual || exit 1
$INNER set-option -g escape-time 0 || exit 1
$INNER select-window -t alpha:main || exit 1

# The bindings and their notes.
[ "$($INNER list-keys -N -T prefix | grep -c 'Switch to a window$')" = 1 ] ||
	fail "no note for Tab"
[ "$($INNER list-keys -N -T prefix | grep -c 'Switch to a session$')" = 1 ] ||
	fail "no note for BTab"
$INNER list-keys -T prefix Tab | grep -q 'switch-mode -kw$' ||
	fail "Tab: $($INNER list-keys -T prefix Tab)"
$INNER list-keys -T prefix BTab | grep -q 'switch-mode -ks$' ||
	fail "BTab: $($INNER list-keys -T prefix BTab)"

$OUTER new-session -d -s outer -x70 -y18 "$INNER attach -t alpha" || exit 1
$OUTER set-option -g status off || exit 1
$OUTER set-option -g window-size manual || exit 1
wait_client_session alpha

# Tab: the window list in a new pane; the first window by name is last,
# charlie:0. Typing a filter and Enter switch the client to the window.
$OUTER send-keys -t outer:0.0 C-b Tab || exit 1
wait_capture '(search)'
wait_capture 'last'
wait_format alpha:main '#{window_panes}' 3
[ "$($INNER list-panes -t alpha:main -F '#{pane_mode}' | grep -c switch-mode)" = 1 ] ||
	fail "no pane is in switch-mode"
$OUTER send-keys -t outer:0.0 -l pick || exit 1
$OUTER send-keys -t outer:0.0 Down Enter || exit 1
wait_client_session bravo
wait_format alpha:main '#{window_panes}' 2
$INNER switch-client -t alpha || exit 1
wait_client_session alpha

# BTab: the session list.
$OUTER send-keys -t outer:0.0 C-b BTab || exit 1
wait_capture '(search)'
wait_capture 'attached'
$OUTER send-keys -t outer:0.0 -l charl || exit 1
$OUTER send-keys -t outer:0.0 Enter || exit 1
wait_client_session charlie
wait_format alpha:main '#{window_panes}' 2
$INNER switch-client -t alpha || exit 1
wait_client_session alpha

# Escape closes the list and its pane without switching.
$OUTER send-keys -t outer:0.0 C-b Tab || exit 1
wait_capture '(search)'
wait_format alpha:main '#{window_panes}' 3
$OUTER send-keys -t outer:0.0 Escape || exit 1
wait_format alpha:main '#{window_panes}' 2
wait_client_session alpha

exit 0
