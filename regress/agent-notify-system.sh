#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agent notifications.
#
# The word "system" in the global option @agents-notify makes the server run the desktop notifier
# (notify-send, with no shell) once for each notice, whether a client is attached or not. Here
# PATH has a fake notify-send that writes its arguments to a file.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
ln -s /bin/cat "$D/claude" || exit 1
# The arguments, each with a "|" after it, one run on a line.
cat >"$D/notify-send" <<'EOF'
#!/bin/sh
d=${0%/*}
for a in "$@"; do printf '%s|' "$a"; done >>"$d/out"
echo >>"$d/out"
EOF
chmod +x "$D/notify-send" || exit 1
PATH="$D:$PATH"

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -f "$D/claude" "$D/notify-send" "$D/out"
	rmdir "$D"
}
fail() { echo "$1"; cleanup; exit 1; }

stop_server $TMUX2
stop_server $TMUX

WANT='--app-name=retmux|retmux|agent claude in main:1.0 is done|'

# wait_lines N: wait (at most about 15 s) until the file has N lines.
wait_lines() {
	n=0
	while [ "$(cat "$D/out" 2>/dev/null | wc -l)" -lt "$1" ]; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "the notifier ran $(cat "$D/out" 2>/dev/null | wc -l) times, not $1"
		sleep 0.05
	done
}

# cycle: the agent of pane %1 shows a sign of work, and then the sign goes away: it is done.
cycle() {
	$TMUX send-keys -t%1 'esc to interrupt' Enter
	n=0
	while [ "$($TMUX display -p -t%1 '#{pane_agent_state}')" != working ]; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "the agent does not work"
		sleep 0.05
	done
	$TMUX send-keys -R -t%1
}

$TMUX new -d -x80 -y24 -s main cat || { cleanup; exit 1; }
$TMUX set -g @agents-notify system || fail "set failed"
# The agent of window 1 is not seen: no client, and later the client shows window 0.
$TMUX neww -d "$D/claude" || fail "neww failed"

# No client is attached: the server runs the notifier once.
cycle
wait_lines 1
# This is a check that nothing happens: it waits for a time.
sleep 1
[ "$(wc -l <"$D/out")" -eq 1 ] || fail "the notifier ran more than once: $(cat "$D/out")"
[ "$(cat "$D/out")" = "$WANT" ] || fail "the notifier got '$(cat "$D/out")'"

# One client is attached: still once for the notice (the option names no terminal channel).
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" ||
	fail "new failed"
n=0
while [ -z "$($TMUX list-clients 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "the client did not attach"
	sleep 0.05
done
cycle
wait_lines 2
sleep 1
[ "$(wc -l <"$D/out")" -eq 2 ] || fail "the notifier did not run twice: $(cat "$D/out")"
[ "$(sort -u "$D/out")" = "$WANT" ] || fail "the notifier got '$(cat "$D/out")'"

cleanup
exit 0
