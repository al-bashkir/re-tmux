#!/bin/sh
# Fails on tmux 3.8 on purpose: a bracketed paste is text, with no replies or mouse keys in it.

. ./regress-common.inc

# Bytes of a paste that look like a mouse sequence or a terminal reply are text,
# also when they come in parts. A paste goes to a command prompt as typed text,
# and a paste into a pane in a mode is dropped.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
INNER="$TEST_TMUX -LtestI$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestO$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
}
trap cleanup 0
trap 'exit 1' 1 2 15

send_raw()
{
	bytes=$(printf '%s' "$1" | od -An -v -tx1)
	$OUTER send-keys -H $bytes || exit 1
}

capture()
{
	$INNER capture-pane -p | tr -d '\n'
}

assert_output()
{
	wait_for_output "$1" capture || fail "got '$(capture)', expected '$1'"
}

$INNER new-session -d -s inner -x80 -y10 \
    "stty raw -echo; printf '\033[?2004h'; exec cat -v" || exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -g mouse on || exit 1
$INNER set-option -g assume-paste-time 0 || exit 1
$INNER set-option -s escape-time 20 || exit 1
$OUTER new-session -d -s outer -x80 -y10 "$INNER attach -t inner" || exit 1
$OUTER set-option -g assume-paste-time 0 || exit 1
wait_for_clients 1 $INNER || fail 'client did not attach'
wait_for_output 1 $INNER display-message -p '#{bracket_paste_flag}' ||
    fail 'pane did not enable bracketed paste'

# A mouse sequence and replies to device attributes and OSC 52.
send_raw "$(printf '\033[200~\033[<0;5;5M\033[?1;2c\033]52;c;eA==\007\033[201~')"
expected='^[[200~^[[<0;5;5M^[[?1;2c^[]52;c;eA==^G^[[201~'
assert_output "$expected"
[ -z "$($INNER list-buffers)" ] || fail 'a pasted reply made a buffer'

# A paste in many reads: each part is read before the next one is sent.
send_raw "$(printf '\033[200~a')"
expected=$expected'^[[200~a'
assert_output "$expected"
for part in b c d; do
	send_raw $part
	expected=$expected$part
	assert_output "$expected"
done
send_raw "$(printf '\033[201~')"
expected=$expected'^[[201~'
assert_output "$expected"

# A paste into the command prompt is its text.
$INNER command-prompt -b "set -g @got '%%'" || exit 1
send_raw "$(printf '\033[200~hello\033[201~\r')"
wait_for_output hello $INNER show-options -gv @got || fail 'prompt: no paste'

# A paste into a pane in copy mode is dropped.
$INNER copy-mode || exit 1
send_raw "$(printf '\033[200~q\033[201~')"
send_raw x
sleep 0.3
output_is 1 $INNER display-message -p '#{pane_in_mode}' ||
    fail 'a pasted q left copy mode'
send_raw q
wait_for_output 0 $INNER display-message -p '#{pane_in_mode}' || fail 'q: no exit'
assert_output "$expected"

exit 0
