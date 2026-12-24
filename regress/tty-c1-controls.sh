#!/bin/sh

# A C1 control in UTF-8 (U+0080 to U+009F) that a pane prints does not reach
# the terminal of the client: U+009B is CSI for many terminals, so text of one
# pane could move the cursor and write over another. This is for the text of a
# pane (also a line drawing character), the title, a hyperlink and the program
# status.
# Fails on tmux 3.8 on purpose: C 3.8 sends these characters to the terminal.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="$TEST_TMUX -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

DIR=$(mktemp -d)
trap '$TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; rm -f $DIR/*; rmdir $DIR' 0 1 15

cat >$DIR/print <<'EOF'
stty raw -echo
read x
printf 'text\302\233box\303\251\r\n'
printf '\033(0q\302\233\033(B\r\n'
printf '\033]8;;http://uri\302\235end\033\\link\033]8;;\033\\\r\n'
printf '\033]2;title\302\220end\007'
printf '\033]7501;state=blocked:kind=ki\302\234nd:app=ap\302\233p\007'
printf 'last'
exec cat
EOF

$TMUX -f/dev/null new -d -x80 -y24 "LC_ALL=C.UTF-8 sh $DIR/print" || exit 1
$TMUX set -g set-titles on || exit 1
$TMUX set -g set-titles-string '#{pane_title}' || exit 1
$TMUX set -as terminal-features ',*:hyperlinks:title:programstatus' || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "sh -c 'read x; TERM=xterm-256color exec $TMUX -u attach'" || exit 1
# The bytes that the client writes to its terminal.
$TMUX2 pipe-pane -t%0 "cat >$DIR/out" || exit 1
$TMUX2 send-keys -t%0 Enter

# wait_out TEXT: wait until the client has written TEXT.
wait_out()
{
	n=0
	until grep -aq "$1" $DIR/out 2>/dev/null; do
		n=$((n + 1))
		[ $n -lt 100 ] || { echo "the client did not write: $1"; od -c $DIR/out | tail -30; exit 1; }
		sleep 0.1
	done
}
wait_out '\[test\|\[0\]'
$TMUX send-keys -t%0 C-j
wait_out last
wait_out title
wait_out http://uri
wait_out ']7501;state=blocked:kind='
sleep 0.5

if LC_ALL=C grep -aq "$(printf '\302[\200-\237]')" $DIR/out; then
	echo "a C1 control reached the terminal:"
	LC_ALL=C grep -a "$(printf '\302[\200-\237]')" $DIR/out | od -c | head -30
	exit 1
fi
# Other characters of two bytes stay.
LC_ALL=C grep -aq "$(printf 'box\303\251')" $DIR/out || { echo "the text changed"; od -c $DIR/out | tail -30; exit 1; }
exit 0
