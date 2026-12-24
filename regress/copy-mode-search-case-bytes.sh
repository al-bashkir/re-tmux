#!/bin/sh

# Fails on tmux 3.8 on purpose: a search that finds nothing is still present.

# A search of copy mode ignores the case only if no byte of the search string
# is an ASCII upper case letter and no byte is 0x80 or more. The rule follows
# the tmux 3.8 binary on x86_64: window_copy_is_lowercase compares a signed
# char with tolower of an unsigned char, so a byte of 0x80 or more is never
# "lower case", in every locale. On a CPU with an unsigned char tmux 3.8 would
# ignore the case there.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

N=0

# check NAME WANT COMMAND PANE ARGUMENT: print PANE in a new pane, and search
# for ARGUMENT with COMMAND from the start of copy mode. WANT is the cursor
# (x:y) and whether a search is present.
check()
{
	name=$1
	want=$2
	cmd=$3
	pane=$4
	arg=$(printf -- "$5")
	N=$((N + 1))
	s=s$N
	$TMUX new-session -d -s $s -x 40 -y 5 "printf '$pane\n'; cat" ||
		fail "$name: new-session failed"
	$TMUX set-window-option -t $s mode-keys vi || fail "$name: set-window-option failed"
	# Wait until the text is in the pane (at most 5 s).
	n=0
	while [ "$($TMUX capture-pane -p -t $s | sed -n 1p | sed 's/ *$//' | wc -c)" -le 1 ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$name: the text did not arrive"
		sleep 0.1
	done
	$TMUX copy-mode -t $s || fail "$name: copy-mode failed"
	$TMUX send-keys -t $s -X top-line || fail "$name: top-line failed"
	$TMUX send-keys -t $s -X start-of-line || fail "$name: start-of-line failed"
	$TMUX send-keys -t $s -X "$cmd" "$arg" || fail "$name: search failed"
	got=$($TMUX display-message -p -t $s \
		'#{copy_cursor_x}:#{copy_cursor_y}:#{search_present}')
	[ "$got" = "$want" ] || fail "$name: the result is $got, want $want"
	$TMUX kill-session -t $s || fail "$name: kill-session failed"
}

for cmd in search-forward-text search-forward; do
	check "$cmd upper case pane" 1:0:1 $cmd 'XAB' 'ab'
	check "$cmd upper case pane and e acute" 0:0:1 $cmd 'XAB\303\251' 'ab\303\251'
	check "$cmd upper case pane and 200" 0:0:1 $cmd 'XAB\200' 'ab\200'
	check "$cmd lower case pane and e acute" 1:0:1 $cmd 'Xab\303\251' 'ab\303\251'
done
for cmd in search-backward-text search-backward; do
	check "$cmd upper case pane" 1:0:1 $cmd 'XAB' 'ab'
	check "$cmd upper case pane and e acute" 0:0:1 $cmd 'XAB\303\251' 'ab\303\251'
	check "$cmd upper case pane and 200" 0:0:1 $cmd 'XAB\200' 'ab\200'
	check "$cmd lower case pane and e acute" 1:0:1 $cmd 'Xab\303\251' 'ab\303\251'
done
# An upper case letter in the search string makes it case sensitive too.
check "upper case search" 0:0:1 search-forward-text 'Xab' 'AB'

stop_server $TMUX || fail "the server does not stop"
exit 0
