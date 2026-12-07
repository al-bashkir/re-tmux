#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @persist.
#
# After a restore, the first bare `new-session` (no flag, no argument: what a bare `retmux` sends)
# attaches to the restored last session, as `new-session -A -s NAME` does, in place of a new
# session. Only the first one: a second bare client makes a new session. A `new-session` with a
# flag in between does not use the rule up, and a bare new-session from a client that is attached
# already makes a new session and does not use it up.
# Safety: the clients run in panes of an outer server on -Ltest2, started by the absolute path of
# the binary under test with TMUX unset. HOME and ZDOTDIR are in the temp directory, so no shell
# reads the rc files of the user. The test never writes under the real $HOME.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
ABS=$(readlink -f "$TEST_TMUX")
TMUX="$TEST_TMUX -f $D/conf -Ltest"
TMUX2="$TEST_TMUX -f /dev/null -Ltest2"
. ./regress-common.inc

# What is in the real state directories of test sockets (keys that end in _test, _test2 and so
# on) before the test: it must be the same after it. Other keys can belong to a live server.
REAL="${HOME:-/nonexistent}/.local/state/retmux"
before=$(ls -laR "$REAL"/*_test* 2>&1)

XDG_STATE_HOME="$D/state"
RETMUX_TEST_PERSIST_MS=200
HOME="$D/home"
ZDOTDIR="$D/home"
export XDG_STATE_HOME RETMUX_TEST_PERSIST_MS HOME ZDOTDIR

printf 'set -g @persist on\n' >"$D/conf"
# Three sessions; the saved last one is named 1 (a name that a target could read as a window index).
cat >"$D/hand.json" <<'EOF2'
{"version":1,"saved":1,"last_session":"1","sessions":[
{"name":"alpha","active":0,"windows":[{"index":0,"name":"w","auto_rename":false,"panes":[{"index":0,"cwd":"/"}]}]},
{"name":"1","active":0,"windows":[{"index":0,"name":"w","auto_rename":false,"panes":[{"index":0,"cwd":"/"}]}]},
{"name":"gamma","active":0,"windows":[{"index":0,"name":"w","auto_rename":false,"panes":[{"index":0,"cwd":"/"}]}]}]}
EOF2
mkdir "$D/home" || exit 1
: >"$D/home/.zshrc"

key() { printf %s "$1" | sed 's,^/,,; s,[^A-Za-z0-9._-],_,g'; }

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	for k in "$D"/state/retmux/*; do
		rm -f "$k"/text/* "$k"/snapshots/* "$k"/state.json "$k"/state.json.tmp "$k"/state.json.bad
		rmdir "$k/text" "$k/snapshots" "$k" 2>/dev/null
	done
	rmdir "$D/state/retmux" "$D/state" 2>/dev/null
	rm -f "$D/conf" "$D/hand.json" "$D/home/.zshrc" "$D/home/.bash_history" "$D/home/.zsh_history" \
		"$D/home/.sh_history" "$D"/tmux-*.log
	rmdir "$D/home" 2>/dev/null
	rmdir "$D"
}
fail() { echo "$1"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

# client: a bare client of -Ltest in a new window of the outer server (by absolute path, no TMUX).
client() { $TMUX2 neww -d "env -u TMUX $ABS -Ltest -f $D/conf" || fail "neww of the client failed"; }
count() { $TMUX list-sessions | wc -l; }
clients() { $TMUX list-clients | wc -l; }

# restart: stop both servers, put the saved state back, start the server with start-server (the
# first command is not a new-session), then the outer server.
restart() {
	stop_server $TMUX2
	stop_server $TMUX
	cp "$D/hand.json" "$S" || fail "cp of the state failed"
	$TMUX start-server || fail "start-server failed"
	wait_until "no sessions after the restore" '[ "$(count)" -eq 3 ]'
	$TMUX2 new -d -x100 -y30 -s outer || fail "the outer server does not start"
}

stop_server $TMUX2
stop_server $TMUX

# The socket path gives the directory of the state: start a server once.
(cd "$D" && $TMUX new -d -s probe) || fail "the first server does not start"
SOCK=$($TMUX display -p '#{socket_path}')
S="$D/state/retmux/$(key "$SOCK")/state.json"
wait_until "no state.json" '[ -f "$S" ]'

# (a) The first bare client attaches to 1, a second one makes a new session.
restart
client
wait_until "no client after the first bare client" '[ "$(clients)" -eq 1 ]'
[ "$($TMUX list-clients -F '#{session_name}')" = 1 ] ||
	fail "the first bare client is in '$($TMUX list-clients -F '#{session_name}')', not in 1"
[ "$(count)" -eq 3 ] || fail "the first bare client made a session: $($TMUX list-sessions -F '#{session_name}')"
client
wait_until "the second bare client made no new session" '[ "$(count)" -eq 4 ]'
wait_until "no second client" '[ "$(clients)" -eq 2 ]'

# (b) A new-session with flags does not use the rule up; the next bare client attaches.
restart
$TMUX new -d -s x || fail "new -d -s x failed"
[ "$(count)" -eq 4 ] || fail "new -d -s x made no session"
$TMUX new -d -x 90 || fail "new -d -x 90 failed"
[ "$(count)" -eq 5 ] || fail "new -d -x 90 made no session"
client
wait_until "no client after new -d" '[ "$(clients)" -eq 1 ]'
[ "$($TMUX list-clients -F '#{session_name}')" = 1 ] ||
	fail "the bare client after new -d is in '$($TMUX list-clients -F '#{session_name}')', not in 1"
[ "$(count)" -eq 5 ] || fail "the bare client after new -d made a session"

# (c) A client that is attached already does not take the rule: a bare new-session from its command
# prompt makes a new session, and the next bare client still attaches to the restored session.
restart
$TMUX2 neww -d -n att "env -u TMUX $ABS -Ltest -f $D/conf attach -t alpha" || fail "neww of the attached client failed"
wait_until "no attached client" '[ "$(clients)" -eq 1 ]'
[ "$($TMUX list-clients -F '#{session_name}')" = alpha ] || fail "the client is not in alpha"
# The keys go to the pane of the outer server, so the inner client reads them: prefix and :, then
# (when the prompt is open: keys that follow : at once would come before it) new and Enter.
$TMUX2 send-keys -t outer:att C-b : || fail "send-keys failed"
wait_until "the command prompt is not open" '$TMUX2 capturep -p -t outer:att | grep -qx ":"'
$TMUX2 send-keys -t outer:att new Enter || fail "send-keys failed"
wait_until "a bare new-session of an attached client made no session" '[ "$(count)" -eq 4 ]'
wait_until "the attached client did not go to the new session" '[ "$($TMUX list-clients -F "#{session_name}")" != alpha ]'
[ "$($TMUX list-clients -F '#{session_name}')" != 1 ] || fail "the attached client was switched to the restored session"
client
wait_until "no second client" '[ "$(clients)" -eq 2 ]'
$TMUX list-clients -F '#{session_name}' | grep -qx 1 || fail "the bare client is not in 1: $($TMUX list-clients -F '#{session_name}')"
[ "$(count)" -eq 4 ] || fail "the bare client made a session"

cleanup
after=$(ls -laR "$REAL"/*_test* 2>&1)
[ "$before" = "$after" ] || { echo "the test changed $REAL"; exit 1; }
exit 0
