#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agent states.
#
# An agent run that has exited is not an agent. As `claude --print` exits, it writes its last
# output (the cursor on), and that output starts a name check while the process is a zombie or has
# lost its command line; its comm still says claude, and @agents-ignore cannot see --print. This
# test makes the zombie on purpose: `exec sleep` takes the place of the parent of claude and never
# reaps it. Then the script writes a word, and the name check of that output runs while the
# zombie exists: the pane gets no agent state, with --print or without. Needs /proc (Linux).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
printf '#!/bin/sh\nexit 0\n' >"$D/claude" || exit 1
# gcm ARGS: claude ARGS exits at once and stays a zombie of `sleep`; after that, a word.
cat >"$D/gcm" <<'EOF' || exit 1
#!/bin/sh
("${0%/*}/claude" "$@" & exec /bin/sleep 60) &
/bin/sleep 1
echo zombie
exec /bin/sleep 600
EOF
chmod 755 "$D/claude" "$D/gcm" || exit 1

cleanup() {
	stop_server $TMUX
	rm -f "$D/claude" "$D/gcm"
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
# zombie PANE: the pane has a zombie claude in its job.
zombie() {
	for p in $(ps -eo pid=,stat=,comm= | awk '$2 ~ /^Z/ && $3 == "claude" { print $1 }'); do
		pane_pid=$($TMUX display -p -t"$1" '#{pane_pid}')
		[ "$(ps -o pgid= -p "$p" | tr -d ' ')" = "$pane_pid" ] && return 0
	done
	return 1
}

stop_server $TMUX

$TMUX new -d -x80 -y24 -s main "$D/gcm --print" || { cleanup; exit 1; }
$TMUX neww -d "$D/gcm" || fail "neww failed"

for p in %0 %1; do
	wait_until "pane $p did not show its word" "$TMUX capture-pane -p -t$p | grep -qx zombie"
	zombie $p || fail "pane $p has no zombie claude: the test did not make the case"
done
# The screen shows the word before the agent event of that output is handled: look for 1.5 s.
n=0
while [ $n -lt 30 ]; do
	for p in %0 %1; do
		[ -z "$(state $p)" ] || fail "the exited run of pane $p has state '$(state $p)'"
	done
	n=$((n + 1))
	sleep 0.05
done

cleanup
exit 0
