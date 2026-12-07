#!/bin/sh

# A target that has bytes that are not valid UTF-8 shows in the error "can't
# find ..." with its bytes, as in tmux 3.8, for a session, a window, a pane and
# a client.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

bad=$(printf 'x\377y')

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap 'rm -rf "$DIR"' 0 1 15

$TMUX new -d -x40 -y10 -s t cat || fail "new"

# check TEXT COMMAND...: the error of the command has the text.
check() {
	text=$1
	shift
	$TMUX "$@" >"$DIR/out" 2>&1
	LC_ALL=C grep -qaF "$text" "$DIR/out" ||
		fail "$* gives no \"$text\": $(od -c <"$DIR/out" | head -4)"
}

check "can't find session: $bad" list-windows -t "$bad"
check "can't find session: $bad" has-session -t "$bad"
check "can't find window: $bad" select-window -t "$bad"
check "can't find window: $bad" select-window -t "t:$bad"
check "can't find pane: $bad" select-pane -t "$bad"
check "can't find pane: $bad" select-pane -t "t:0.$bad"
check "can't find client: $bad" detach-client -t "$bad"

# The matching is on bytes: a pattern that starts with the byte 0xff does not match a
# name that starts with U+FFFD.
$TMUX new -d -s "$(printf '\357\277\275abc')" cat || fail "new u"
check "can't find session: $(printf '\377*')" has-session -t "$(printf '\377*')"

$TMUX kill-server 2>/dev/null
exit 0
