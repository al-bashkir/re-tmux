#!/bin/sh

# The I modifier gives information about a client (tmux b44cdf1006): I/f:name
# is 1 if the terminal has the feature name, I/c:name is 1 if the terminal has
# the capability name (kmous, Ms), and I/e:name is the value of an environment
# variable of the client; all of them are empty when there is no attached
# client (or none is given).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color B26_VAR=hello $TMUX attach" || exit 1
sleep 1
C=$($TMUX list-clients -F '#{client_name}')
[ -n "$C" ] || fail "no client"

# chk FORMAT WANT: the format for the client, and without a client.
chk() {
	got=$($TMUX display-message -p -c "$C" "$1")
	[ "$got" = "$2" ] || fail "$1: got '$got', want '$2'"
}

chk '#{I/e:B26_VAR}' hello
chk '#{I/e:B26_UNSET}' ''
chk '#{I/e:TERM}' xterm-256color
chk '#{I/c:kmous}' 1
chk '#{I/c:nosuchcap}' 0
chk '#{I/f:mouse}' 1
chk '#{I/f:focus}' 1
chk '#{I/f:sixel}' 0
chk '#{?#{I/c:kmous},yes,no}' yes

# No attached client (a server that has none): empty.
TMUX3="$TEST_TMUX -f/dev/null -Ltest3"
$TMUX3 kill-server 2>/dev/null
$TMUX3 new -d -x80 -y24 'sleep 100' || exit 1
for f in '#{I/e:TERM}' '#{I/c:kmous}' '#{I/f:mouse}'; do
	got=$($TMUX3 display-message -p "$f")
	[ -z "$got" ] || { $TMUX3 kill-server; fail "$f without a client: got '$got'"; }
done
$TMUX3 kill-server

# No argument: the modifier does nothing and the name is a plain format.
got=$($TMUX display-message -p -c "$C" '#{I:session_name}')
[ "$got" = "$($TMUX display-message -p '#{session_name}')" ] || fail "I without argument: '$got'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
