#!/bin/sh

# command-prompt: the prompt of a template shows the name of its command in
# brackets (a prompt with no template shows a colon); -p gives the prompts
# (one for each comma) and -I their inputs, -F expands the template, -1 takes
# one key, -N takes digits only, -k takes a key name; without -b the command
# waits for the answer; a type that is not known, and a prompt that is open
# already, give no prompt.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# prompt TEXT: wait (at most 5 s) until the outer screen shows (or, with
# SHOWN=no, does not show) the text.
prompt()
{
	n=0
	while :; do
		if $TMUX2 capture-pane -p | grep -qF "$1"; then
			[ "${SHOWN:-yes}" = yes ] && return 0
		else
			[ "${SHOWN:-yes}" = no ] && return 0
		fi
		n=$((n + 1))
		[ $n -le 50 ] || fail "prompt '$1': shown is not ${SHOWN:-yes}: $($TMUX2 capture-pane -p | grep -v '^$' | tail -n 2)"
		sleep 0.1
	done
}

# result WANT: wait (at most 5 s) until @r is WANT.
result()
{
	n=0
	while :; do
		got=$($TMUX show-options -gqv @r)
		[ "$got" = "$1" ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "@r is '$got', want '$1'"
		sleep 0.1
	done
}

# last: the last line of the outer screen that is not empty.
last() { $TMUX2 capture-pane -p | grep -v '^$' | tail -n 1; }

$TMUX new-session -d -s s -x 80 -y 24 cat || fail "new-session failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

# The default prompt: a colon with no template, the command in brackets with one.
$TMUX command-prompt -b || fail "command-prompt failed"
prompt ":"
want "no template" "$(last)" ":"
$TMUX2 send-keys C-c
prompt "[s] 0:"
$TMUX command-prompt -b "set -g @r %1" || fail "command-prompt failed"
prompt "(set)"
$TMUX2 send-keys -l abc
$TMUX2 send-keys Enter
result abc
SHOWN=no prompt "(set)"

# A prompt that is open already: the second command-prompt shows nothing and
# the first one stays.
$TMUX command-prompt -b -p "first:" "set -g @r %1" || fail "command-prompt failed"
prompt "first:"
$TMUX command-prompt -b -p "second:" "set -g @r %1" || fail "second command-prompt failed"
sleep 0.3
want "open prompt" "$(last)" "first:"
$TMUX2 send-keys -l x
$TMUX2 send-keys Enter
result x

# -p with one prompt for each comma, and -I with an input for each.
$TMUX command-prompt -b -p "one,two" -I "a,b" "set -g @r %1-%2" || fail "command-prompt failed"
prompt "one a"
$TMUX2 send-keys Enter
prompt "two b"
$TMUX2 send-keys -l c
$TMUX2 send-keys Enter
result a-bc
$TMUX command-prompt -b -p "one,two,three" -I "a" "set -g @r '%1-%2-%3'" || fail "command-prompt failed"
prompt "one a"
$TMUX2 send-keys Enter
prompt "two"
$TMUX2 send-keys Enter
prompt "three"
$TMUX2 send-keys Enter
result a--

# -I with no -p.
$TMUX command-prompt -b -I "seed" "set -g @r %1" || fail "command-prompt failed"
prompt "(set) seed"
$TMUX2 send-keys Enter
result seed

# -F expands the template when the command is run, before the answer.
$TMUX command-prompt -b -F -p "q:" "set -g @r '#{session_name}-%1'" || fail "command-prompt failed"
prompt "q:"
$TMUX2 send-keys -l z
$TMUX2 send-keys Enter
result s-z
$TMUX command-prompt -b -p "q:" "set -g @r '#{session_name}-%1'" || fail "command-prompt failed"
prompt "q:"
$TMUX2 send-keys -l z
$TMUX2 send-keys Enter
result '#{session_name}-z'

# -1: the first key is the answer.
$TMUX command-prompt -b -1 -p "key:" "set -g @r %1" || fail "command-prompt failed"
prompt "key:"
$TMUX2 send-keys -l k
result k
SHOWN=no prompt "key:"

# -N: digits are the answer, with Enter; a key that is not a digit closes the
# prompt and the command gets an empty answer.
$TMUX command-prompt -b -N -p "num:" "set -g @r %1" || fail "command-prompt failed"
prompt "num:"
$TMUX2 send-keys -l 4
$TMUX2 send-keys Enter
result 4
SHOWN=no prompt "num:"
$TMUX command-prompt -b -N -p "num:" "set -g @r %1" || fail "command-prompt failed"
prompt "num:"
$TMUX2 send-keys -l a
SHOWN=no prompt "num:"
result 4

# -k: the key name is the answer.
$TMUX command-prompt -b -k -p "name:" "set -g @r %1" || fail "command-prompt failed"
prompt "name:"
$TMUX2 send-keys F5
result F5
SHOWN=no prompt "name:"

# -T: the type of the prompt gives its history; an unknown type is an error.
for type in command search; do
	$TMUX command-prompt -b -T $type -p "$type:" "set -g @r %1-$type" || fail "-T $type failed"
	prompt "$type:"
	$TMUX2 send-keys -l v
	$TMUX2 send-keys Enter
	result "v-$type"
done
out=$($TMUX command-prompt -T nosuch 2>&1) && fail "-T nosuch: no error"
want "-T nosuch" "$out" "unknown type: nosuch"

# Without -b the command waits for the answer, and goes on after it.
$TMUX set -gu @r
(
	$TMUX command-prompt -p "wait:" "set -g @r %1" \; set -g @after done
	echo finished >"$OUT/finished"
) &
prompt "wait:"
[ -z "$($TMUX show-options -gqv @after)" ] || fail "the command did not wait"
$TMUX2 send-keys -l w
$TMUX2 send-keys Enter
result w
n=0
while [ ! -f "$OUT/finished" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the command did not finish"
	sleep 0.1
done
want "after" "$($TMUX show-options -gqv @after)" "done"

# An error in the command that the answer makes.
$TMUX command-prompt -b -p "bad:" "nosuch %1" || fail "command-prompt failed"
prompt "bad:"
$TMUX2 send-keys -l q
$TMUX2 send-keys Enter
SHOWN=no prompt "bad:"

exit 0
