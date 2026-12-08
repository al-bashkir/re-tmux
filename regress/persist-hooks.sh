#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @persist.
#
# The agent integrations in contrib/agents report the session ID of an agent to the pane it runs in
# (set-agent-state -i). The hook commands are read from the JSON files there, and run as the agent
# runs them: with `sh -c`, the JSON of the event on stdin, and an environment of its own. Claude
# Code: a start gives the ID, a subagent (agent_id) does not. Codex: a thread that is not the
# one of the event (CODEX_THREAD_ID) does not. gemini: a start gives the ID, stdout stays empty.
# agy: SessionStart and PreInvocation give the ID, stdout is always {}. The pi and omp extension
# and the opencode TUI plugin are loaded by node with a fake pi or opencode api and a fake retmux
# that only logs its arguments. Needs jq (the node part needs node too) and /proc (Linux): the
# agents are scripts named claude, codex, gemini and agy, run by their path.
#
# A hook can only reach the server of this test: its retmux is a wrapper with -S.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TEST_TMUX=$(readlink -f "$TEST_TMUX")
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

command -v jq >/dev/null 2>&1 || { echo "persist-hooks: jq is not installed, skipped"; exit 0; }
NODE=$(command -v node 2>/dev/null)
CONTRIB=$(readlink -f ../contrib/agents)
REAL_STATE=$HOME/.local/state/retmux
# The real state of test sockets (keys that end in _test...): other keys can be a live server.
BEFORE=$(ls -lAR --time-style=full-iso "$REAL_STATE"/*_test* 2>&1)

D=$(mktemp -d) || exit 1
mkdir "$D/bin" "$D/fakebin" || exit 1
: >"$D/.zshrc"
: >"$D/conf"
# The fake agents: with an argument they print a line every 0.1 s (the name of a pane is read at
# an output, at most once a second), and they run until the file stop exists.
for a in claude codex gemini agy; do
	cat >"$D/$a" <<'EOF2'
#!/bin/sh
while [ ! -e "${0%/*}/stop" ]; do
	[ $# -eq 0 ] || echo ready
	sleep 0.1
done
EOF2
	chmod 755 "$D/$a" || exit 1
done
# A fake retmux for the extension: it only writes its arguments to a log.
cat >"$D/fakebin/retmux" <<EOF2
#!/bin/sh
echo "\$*" >>"$D/log"
EOF2
chmod 755 "$D/fakebin/retmux" || exit 1
export HOME=$D ZDOTDIR=$D XDG_STATE_HOME=$D/state

cleanup() {
	: >"$D/stop"
	stop_server $TMUX
	cd "$D" && rm -f claude codex gemini agy stop conf .zshrc .bash_history .zsh_history bin/retmux fakebin/retmux log out harness.mjs tui.mjs \
		start.json sub.json codex1.json codex2.json codex3.json gem1.json agy0.json agy1.json agy2.json
	rmdir bin fakebin state 2>/dev/null
	cd / && rmdir "$D"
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

session() { $TMUX display -p -t"$1" '#{pane_agent_session}'; }

# hook_at JQPATH FILE PANE JSON [VAR=VALUE...]: run the command at JQPATH of FILE as an agent does.
hook_at() {
	q=$1 f=$2 p=$3 j=$4
	shift 4
	cmd=$(jq -r "$q" "$CONTRIB/$f") || return 1
	[ -n "$cmd" ] && [ "$cmd" != null ] || return 1
	env -i PATH="$D/bin:/usr/bin:/bin" TMUX_PANE="$p" TMUX="$SOCK,1,0" "$@" sh -c "$cmd" <"$D/$j"
}
# hook FILE PANE JSON [VAR=VALUE...]: the same for the SessionStart hook of a Claude Code shape.
hook() { hook_at '.hooks.SessionStart[0].hooks[0].command' "$@"; }

stop_server $TMUX

$TMUX -f "$D/conf" new -d -x80 -y24 -s main || { cleanup; exit 1; }
SOCK=$($TMUX display -p '#{socket_path}')
printf '#!/bin/sh\nexec %s -S %s "$@"\n' "$TEST_TMUX" "$SOCK" >"$D/bin/retmux"
chmod 755 "$D/bin/retmux" || fail "chmod failed"
# %1: Claude, %2: Codex, %3: gemini, %4: agy.
for p in 1 2 3 4; do
	$TMUX neww -d || fail "neww failed"
done
$TMUX send-keys -t%1 "$D/claude say" Enter
$TMUX send-keys -t%2 "$D/codex say" Enter
$TMUX send-keys -t%3 "$D/gemini say" Enter
$TMUX send-keys -t%4 "$D/agy say" Enter
for p in 1 2 3 4; do
	wait_until "pane %$p has state '$($TMUX display -p -t%$p '#{pane_agent_state}')', not 'idle'" \
		'[ "$($TMUX display -p -t%$p "#{pane_agent_state}")" = idle ]'
done

printf '{"session_id":"sess-1","hook_event_name":"SessionStart","source":"startup"}\n' >"$D/start.json"
printf '{"session_id":"sub-1","agent_id":"a1","hook_event_name":"SessionStart"}\n' >"$D/sub.json"
printf '{"session_id":"thr-1","hook_event_name":"SessionStart","source":"startup"}\n' >"$D/codex1.json"
printf '{"session_id":"sub-2","hook_event_name":"SessionStart","source":"startup"}\n' >"$D/codex2.json"
printf '{"session_id":"thr-3","hook_event_name":"SessionStart","source":"resume"}\n' >"$D/codex3.json"

# Claude Code: a start sets the ID, a subagent does not, a pane that is not the agent's is left
# alone (no TMUX_PANE: nothing to do).
[ -z "$(session %1)" ] || fail "pane %1 has session '$(session %1)' before the hook"
hook claude-code-settings.json %1 start.json || fail "the Claude hook failed"
[ "$(session %1)" = sess-1 ] || fail "Claude: pane %1 has session '$(session %1)', not 'sess-1'"
hook claude-code-settings.json %1 sub.json || fail "the Claude hook failed for a subagent"
[ "$(session %1)" = sess-1 ] || fail "Claude: a subagent changed the session to '$(session %1)'"
hook claude-code-settings.json "" sub.json || fail "the Claude hook failed with no pane"
[ -z "$(session %2)" ] || fail "Claude: pane %2 has session '$(session %2)'"

# Codex: the thread of the event, a thread that is not it, no thread.
hook codex-hooks.json %2 codex1.json CODEX_THREAD_ID=thr-1 || fail "the Codex hook failed"
[ "$(session %2)" = thr-1 ] || fail "Codex: pane %2 has session '$(session %2)', not 'thr-1'"
hook codex-hooks.json %2 codex2.json CODEX_THREAD_ID=thr-1 || fail "the Codex hook failed for a subagent"
[ "$(session %2)" = thr-1 ] || fail "Codex: a subagent changed the session to '$(session %2)'"
hook codex-hooks.json %2 codex3.json || fail "the Codex hook failed with no thread"
[ "$(session %2)" = thr-3 ] || fail "Codex: pane %2 has session '$(session %2)', not 'thr-3'"

# gemini: a start sets the ID, and stdout stays empty (gemini reads it as JSON).
printf '{"session_id":"gem-1","hook_event_name":"SessionStart","source":"startup"}\n' >"$D/gem1.json"
out=$(hook gemini-settings.json %3 gem1.json) || fail "the gemini hook failed"
[ "$(session %3)" = gem-1 ] || fail "gemini: pane %3 has session '$(session %3)', not 'gem-1'"
[ -z "$out" ] || fail "gemini: the hook printed '$out'"

# agy: SessionStart (a new conversation) and PreInvocation (a resumed one, or after /clear) set
# the ID; no ID changes nothing. agy reads stdout as JSON: always {}.
printf '{"conversationId":"agy-1","hookEventName":"SessionStart"}\n' >"$D/agy1.json"
printf '{"conversationId":"agy-2","hookEventName":"PreInvocation"}\n' >"$D/agy2.json"
printf '{}\n' >"$D/agy0.json"
out=$(hook_at '.retmux.SessionStart[0].command' antigravity-hooks.json %4 agy1.json) ||
	fail "the agy SessionStart hook failed"
[ "$(session %4)" = agy-1 ] || fail "agy: pane %4 has session '$(session %4)', not 'agy-1'"
[ "$out" = '{}' ] || fail "agy: SessionStart printed '$out', not '{}'"
out=$(hook_at '.retmux.PreInvocation[0].command' antigravity-hooks.json %4 agy2.json) ||
	fail "the agy PreInvocation hook failed"
[ "$(session %4)" = agy-2 ] || fail "agy: pane %4 has session '$(session %4)', not 'agy-2'"
[ "$out" = '{}' ] || fail "agy: PreInvocation printed '$out', not '{}'"
out=$(hook_at '.retmux.PreInvocation[0].command' antigravity-hooks.json %4 agy0.json) ||
	fail "the agy hook failed with no ID"
[ "$(session %4)" = agy-2 ] || fail "agy: no ID changed the session to '$(session %4)'"
[ "$out" = '{}' ] || fail "agy: with no ID it printed '$out', not '{}'"

# The extension: needs node that loads a .ts file.
if [ -z "$NODE" ]; then
	echo "persist-hooks: node is not installed, the extension was not run"
else
	cat >"$D/harness.mjs" <<'EOF2'
const mod = await import(process.env.EXT);
const handlers = {};
mod.default({ on: (name, fn) => { handlers[name] = fn; } });
const mode = process.argv[2];
const file = { abs: "/tmp/x.jsonl", rel: "rel/x.jsonl", none: undefined }[mode];
handlers.session_start({}, { sessionManager: { getSessionFile: () => file, getSessionId: () => "id1" } });
EOF2
	ext() {
		rm -f "$D/log"
		env -i PATH="$D/fakebin:/usr/bin:/bin" "$@" "$NODE" "$D/harness.mjs" "$mode" >"$D/out" 2>&1 ||
			{ cat "$D/out"; rm -f "$D/out"; fail "extension ($mode): node failed"; }
		rm -f "$D/out"
	}
	EXT=$CONTRIB/retmux-agent-state.ts
	for mode in abs rel none; do
		ext EXT="$EXT" TMUX_PANE=%99
		case $mode in abs) want="/tmp/x.jsonl" ;; *) want=id1 ;; esac
		[ "$(cat "$D/log" 2>/dev/null)" = "set-agent-state -t %99 -i $want" ] ||
			fail "extension ($mode): log is '$(cat "$D/log" 2>/dev/null)'"
	done
	mode=abs
	ext EXT="$EXT"
	[ ! -e "$D/log" ] || fail "extension: called retmux with no TMUX_PANE"
	rm -f "$D/out"

	# The opencode TUI plugin with a fake opencode api. The session that the TUI shows is
	# reported as its top session (c1 is a child of p1), once, and again when the TUI shows
	# another one; nothing for a screen that is not a session, a session not loaded yet, or
	# no TMUX_PANE. The argument of tui.mjs is the case.
	cat >"$D/tui.mjs" <<'EOF2'
import { existsSync, readFileSync } from "node:fs";
const mod = await import(process.env.EXT);
const sessions = { p1: { id: "p1" }, c1: { id: "c1", parentID: "p1" }, p2: { id: "p2" } };
const routes = {
	child: { type: "session", sessionID: "c1" },
	home: { type: "home" },
	unloaded: { type: "session", sessionID: "x9" },
};
const kind = process.argv[2];
let route = routes[kind];
const disposers = [];
mod.default.setup({
	ui: { router: { current: () => route } },
	data: { session: { get: (id) => sessions[id] } },
	lifecycle: { onDispose: (fn) => disposers.push(fn) },
});
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const lines = () => (existsSync(process.env.LOG) ? readFileSync(process.env.LOG, "utf8").trim().split("\n") : []);
async function until(n) {
	for (let i = 0; i < 60 && lines().length < n; i++) await sleep(50);
}
if (kind === "child" && process.env.TMUX_PANE) {
	await until(1);
	route = { type: "session", sessionID: "p2" };
	await until(2);
} else {
	await sleep(1500);
}
for (const fn of disposers) fn();
EOF2
	tui() {
		rm -f "$D/log"
		env -i PATH="$D/fakebin:/usr/bin:/bin" LOG="$D/log" EXT="$CONTRIB/retmux-tui-session.js" "$@" \
			"$NODE" "$D/tui.mjs" "$kind" >"$D/out" 2>&1 ||
			{ cat "$D/out"; rm -f "$D/out"; fail "opencode plugin ($kind): node failed"; }
		rm -f "$D/out"
	}
	kind=child
	tui TMUX_PANE=%99
	want=$(printf 'set-agent-state -t %%99 -i p1\nset-agent-state -t %%99 -i p2')
	[ "$(cat "$D/log" 2>/dev/null)" = "$want" ] ||
		fail "opencode plugin ($kind): log is '$(cat "$D/log" 2>/dev/null)'"
	for kind in home unloaded; do
		tui TMUX_PANE=%99
		[ ! -e "$D/log" ] || fail "opencode plugin ($kind): log is '$(cat "$D/log")'"
	done
	kind=child
	tui
	[ ! -e "$D/log" ] || fail "opencode plugin: called retmux with no TMUX_PANE"
fi

AFTER=$(ls -lAR --time-style=full-iso "$REAL_STATE"/*_test* 2>&1)
[ "$BEFORE" = "$AFTER" ] || fail "the state directory of the user changed"

cleanup
exit 0
