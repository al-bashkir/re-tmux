#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 loads the configuration again for the next client.
#
# The client that started the server is lost while the configuration file is being loaded. The
# next client waits until the file is done, and the file is loaded one time only.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -S$DIR/sock"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

cat <<EOF >"$DIR/conf"
set -ga @loads x
run-shell -b 'touch $DIR/ready'
run-shell 'sleep 2'
new-session -d -s keep 'sleep 100'
set -g @done yes
EOF

$TMUX -f"$DIR/conf" new-session -d -s first 'sleep 100' &
pid=$!
i=0
while [ ! -f "$DIR/ready" ]; do
	[ "$i" -eq 100 ] && exit 1
	i=$((i + 1))
	sleep 0.05
done
kill "$pid"
wait "$pid" 2>/dev/null

out=$($TMUX display-message -p '#{@loads} #{@done}')
[ "$out" = "x yes" ] || {
	echo "the second client saw '$out'"
	exit 1
}
sleep 1
out=$($TMUX show-options -gqv @loads)
[ "$out" = x ] || {
	echo "the file was loaded more than one time: '$out'"
	exit 1
}
exit 0
