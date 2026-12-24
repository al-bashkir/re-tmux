#!/bin/sh
# Fails on tmux 3.8 on purpose: it has no [ and ] in copy-mode-vi

# [ and ] go to the previous and the next prompt in copy mode with vi keys.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
. ./regress-common.inc
trap 'stop_server $TMUX' EXIT

$TMUX new-session -d 'exec cat' || exit 1
for key in '[' ']'; do
	out=$($TMUX list-keys -T copy-mode-vi "$key") || exit 1
	case $key in
	'[') want=previous-prompt ;;
	*) want=next-prompt ;;
	esac
	case $out in
	*"send-keys -X $want") ;;
	*)
		echo "$key is bound to: $out" >&2
		exit 1
		;;
	esac
done

exit 0
