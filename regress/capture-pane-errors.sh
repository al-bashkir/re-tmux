#!/bin/sh

# capture-pane: -a with no alternate screen is an error, and with -q it gives an
# empty line (-p) or no buffer; -b names the buffer; a control client gets the
# text between %begin and %end; -H gives the hyperlinks; -R gives the raw grid.
# clear-history clears the history (and with -H the hyperlinks).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# check GOT WANT WHAT
check()
{
	[ "$1" = "$2" ] || fail "$3: got '$1', want '$2'"
}

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# The pane shows two lines and a hyperlink.
cmd='printf "ab\ncd\n\033]8;;http://x.y\033\\\\link\033]8;;\033\\\\\n"; sleep 100'
$TMUX new-session -d -x 20 -y 3 -s c "$cmd" || fail "new-session failed"
$TMUX new-session -d -x 20 -y 3 -s d "sleep 100" || fail "new-session d failed"
n=0
until [ "$($TMUX capture-pane -p -t c | tr '\n' ' ')" = 'cd link  ' ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the pane shows '$($TMUX capture-pane -p -t c | tr '\n' ' ')'"
	sleep 0.1
done

# No alternate screen.
check "$(err capture-pane -a -p -t c)" "no alternate screen" "-a"
check "$($TMUX capture-pane -a -q -p -t c | od -An -c | tr -d ' ')" '\n' "-a -q -p"
$TMUX capture-pane -a -q -t c || fail "capture-pane -a -q failed"
check "$($TMUX list-buffers | wc -l | tr -d ' ')" 0 "-a -q makes no buffer"

# The buffer.
$TMUX capture-pane -b named -t c || fail "capture-pane -b failed"
check "$($TMUX list-buffers -F '#{buffer_name}')" named "-b"
check "$($TMUX show-buffer -b named | tr '\n' ' ')" 'cd link  ' "buffer text"
$TMUX capture-pane -t c || fail "capture-pane failed"
check "$($TMUX list-buffers -F '#{buffer_name}' | tr '\n' ' ')" 'buffer0 named ' "buffer names"

# The hyperlinks, the escape sequences and the raw grid.
check "$($TMUX capture-pane -pH -t c)" 'http://x.y' "-H"
check "$($TMUX capture-pane -pe -t c | grep -c '8;;http://x.y')" 1 "-e"
check "$($TMUX capture-pane -pR -t c | head -n 1)" 'G 20x3 (1/2000)' "-R"

# A control client gets the text between %begin and %end (the numbers differ).
got=$( (printf 'capture-pane -p -t c:0\ncapture-pane -a -p -t c:0\ncapture-pane -a -q -p -t c:0\ncapture-pane -pH -t c:0\n'; sleep 1) |
	$TMUX -C attach -t d | sed -n -e 's/^%\(begin\|end\|error\) .*/%\1/p' -e '/^[^%]/p' | paste -sd'|')
check "$got" '%begin|%end|%begin|cd|link|%end|%begin|no alternate screen|%error|%begin|%end|%begin|http://x.y|%end' "control client"

# clear-history.
check "$($TMUX display-message -p -t c '#{history_size}')" 1 "history before clear-history"
$TMUX clear-history -t c || fail "clear-history failed"
check "$($TMUX display-message -p -t c '#{history_size}')" 0 "history after clear-history"
$TMUX clear-history -H -t c || fail "clear-history -H failed"
check "$($TMUX capture-pane -pH -t c)" '' "hyperlinks after clear-history -H"

exit 0
