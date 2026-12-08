#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agent states.
#
# A pane gets an agent state when its foreground job runs a known agent: a name that is new in the
# list (agy), a job whose leader is a launcher script and whose child is the agent (omp), and a
# name that the user adds with the option @agents-names (mytool), which takes effect at the next
# output of the pane. A program that is not in the list gives no state. Needs /proc (Linux).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
ln -s /bin/cat "$D/agy" || exit 1
ln -s /bin/cat "$D/omp" || exit 1
ln -s /bin/cat "$D/mytool" || exit 1
cat >"$D/launcher" <<'EOF'
#!/bin/sh
"${0%/*}/omp"
exit 0
EOF
chmod 755 "$D/launcher" || exit 1

cleanup() {
	stop_server $TMUX
	rm -f "$D/agy" "$D/omp" "$D/mytool" "$D/launcher"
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

state() { $TMUX display -p -t"$1" '#{pane_agent_state}'; }
# wait_state PANE STATE: wait until the pane has the state.
wait_state() { wait_until "pane $1 has state '$(state "$1")', not '$2'" '[ "$(state '"$1"')" = '"$2"' ]'; }

stop_server $TMUX

$TMUX new -d -x80 -y24 -s main cat || { cleanup; exit 1; }
$TMUX neww -d "$D/agy" || fail "neww failed"
$TMUX neww -d "$D/launcher" || fail "neww failed"
$TMUX neww -d "$D/mytool" || fail "neww failed"
for p in %1 %2 %3; do
	$TMUX send-keys -t$p hello Enter
done

# A new name, and an agent that is the child of the leader of the job. A new agent is idle.
wait_state %1 idle
wait_state %2 idle

# A name that is not in the list gives no state, when its output was handled.
wait_until "the output of %3 was not handled" '[ "$($TMUX capture-pane -p -t%3 | grep -c hello)" = 2 ]'
[ -z "$(state %3)" ] || fail "pane %3 has state '$(state %3)'"

# The option adds the name, and the next output makes the agent.
$TMUX set -g @agents-names 'other mytool' || fail "set failed"
wait_until "pane %3 has state '$(state %3)', not 'idle'" \
	'$TMUX send-keys -t%3 hello Enter; [ "$(state %3)" = idle ]'

cleanup
exit 0
