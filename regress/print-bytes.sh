#!/bin/sh

# A message that command output prints keeps its bytes, also when they are
# not valid UTF-8, as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

bad=$(printf 'a\377b')
want=$(printf 'a\377b\n' | od -An -c)

$TMUX new -d 'sleep 100' || exit 1

out=$($TMUX display -p "$bad" | od -An -c)
[ "$out" = "$want" ] || fail "display -p: got '$out', want '$want'"

# A bad byte at the start of the message stays too.
bad2=$(printf '\377x')
want2=$(printf '\377x\n' | od -An -c)
out=$($TMUX display -p "$bad2" | od -An -c)
[ "$out" = "$want2" ] || fail "display -p: got '$out', want '$want2'"

# Lines that a list command or -P prints, and run-shell output, keep a bad
# byte from an option value.
$TMUX set -g @o "$bad" || fail "set @o"
$TMUX set-buffer x || fail "set-buffer"
$TMUX bind -T bytes x set -g @n 1 || fail "bind"

check() {
	name=$1
	shift
	out=$("$@" | od -An -c)
	[ "$out" = "$want" ] || fail "$name: got '$out', want '$want'"
}

check list-sessions $TMUX list-sessions -F '#{@o}'
check list-windows $TMUX list-windows -F '#{@o}'
check list-panes $TMUX list-panes -F '#{@o}'
check list-buffers $TMUX list-buffers -F '#{@o}'
check list-keys $TMUX list-keys -T bytes -F '#{@o}'
check list-commands $TMUX list-commands -F '#{@o}' new-window
check new-window $TMUX new-window -d -P -F '#{@o}' 'sleep 100'
check split-window $TMUX split-window -d -P -F '#{@o}' 'sleep 100'
check new-session $TMUX new-session -d -s s2 -P -F '#{@o}' 'sleep 100'
check break-pane $TMUX break-pane -d -P -F '#{@o}'
check run-shell $TMUX run-shell "printf 'a\\377b'"

# A bad byte in the -F template itself stays too.
want=$(printf 'x\377y\n' | od -An -c)
xbad=$(printf 'x\377y')
check new-window-template $TMUX new-window -d -P -F "$xbad" 'sleep 100'
check split-window-template $TMUX split-window -d -P -F "$xbad" 'sleep 100'
check new-session-template $TMUX new-session -d -s s3 -P -F "$xbad" 'sleep 100'
$TMUX split-window -d 'sleep 100' || fail "split-window"
check break-pane-template $TMUX break-pane -d -P -F "$xbad"
want=$(printf 'a\377b\n' | od -An -c)

# list-clients needs a client: a control client that reads a FIFO.
dir=$(mktemp -d) || exit 1
mkfifo "$dir/fifo" || exit 1
$TMUX -C attach -t 0 <"$dir/fifo" >/dev/null &
pid=$!
exec 3>"$dir/fifo"
i=0
while [ -z "$($TMUX list-clients -F x)" ] && [ $i -lt 100 ]; do
	sleep 0.1
	i=$((i + 1))
done
out=$($TMUX list-clients -F '#{@o}' | od -An -c)
exec 3>&-
wait $pid
rm -rf "$dir"
[ "$out" = "$want" ] || fail "list-clients: got '$out', want '$want'"

$TMUX kill-server 2>/dev/null
exit 0
