#!/bin/sh

# The keys that move the choice of a menu and the keys that end it: the arrow
# keys, j and k, g and G, Home and End, PageUp and PageDown, the key of an item,
# Enter, and the keys that close the menu. A dim item (a name that starts with
# -) and a separator are never chosen. Each run opens the menu, sends the keys,
# and presses Enter; the item that ran sets @sel.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"

cleanup()
{
	stop_server "$TMUX2"
	stop_server "$TMUX"
}
trap cleanup 0 1 15
stop_server "$TMUX2"
stop_server "$TMUX"

status=0

$TMUX new -d -x60 -y30 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x60 -y30 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
i=0
while [ -z "$($TMUX list-clients -F x 2>/dev/null)" ]; do
	i=$((i + 1))
	[ $i -lt 100 ] || { echo "the client did not attach"; exit 1; }
	sleep 0.05
done

# send KEY: send a key to the client. Home and End go as the sequences that the
# terminal sends, because the key names of send-keys depend on the terminal of
# the outer server.
send()
{
	case $1 in
	End) $TMUX2 send-keys -l "$(printf '\033[F')" ;;
	Home) $TMUX2 send-keys -l "$(printf '\033[H')" ;;
	*) $TMUX2 send-keys "$1" ;;
	esac
}

# run NAME WANT KEY...: open the menu, send the keys, and press Enter (or not,
# if the keys end with the word none, which means the menu must have closed).
run()
{
	name=$1
	want=$2
	shift 2
	$TMUX set -g @sel none
	$TMUX display-menu -x0 -y0 \
	    One "" "set -g @sel 1" \
	    Two "" "set -g @sel 2" \
	    Three "" "set -g @sel 3" \
	    -Dim4 "" "set -g @sel 4" \
	    "" \
	    Six "" "set -g @sel 6" \
	    Seven "" "set -g @sel 7" \
	    Eight "" "set -g @sel 8" \
	    Nine "" "set -g @sel 9" \
	    Ten "" "set -g @sel 10" \
	    -Dim11 "" "set -g @sel 11" \
	    Twelve "" "set -g @sel 12" \
	    Thirteen "" "set -g @sel 13" \
	    Fourteen "" "set -g @sel 14" \
	    Fifteen x "set -g @sel 15" \
	    Sixteen "" "set -g @sel 16" &
	sleep 0.3
	for key in "$@"; do
		send "$key"
		sleep 0.1
	done
	$TMUX2 send-keys Enter
	i=0
	got=none
	while [ $i -lt 30 ]; do
		i=$((i + 1))
		got=$($TMUX show -gqv @sel)
		[ "$got" != none ] && break
		sleep 0.1
	done
	wait
	[ "$got" = "$want" ] || { echo "$name: chose $got, want $want"; status=1; }
}

run first 1
run down 2 Down
run j 2 j
run up 16 Up
run k 16 k
run down-down-down 6 Down Down Down
run up-from-six 3 Down Down Down Up
run wrap-down 1 Up Down
run end 16 End
run G 16 G
run home 1 End Home
run g 1 End g
run page-down 8 NPage
run page-down-twice 14 NPage NPage
run page-up-from-end 10 End PPage
run page-up-twice 3 End PPage PPage
run C-b 10 End C-b
run item-key 15 x
run tab 1 Tab
run bspace 1 BSpace
run C-f 1 C-f
run unknown-key 1 z
run quit none q
run C-c none C-c
run C-g none C-g
exit $status
