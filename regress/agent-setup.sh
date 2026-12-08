#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no setup-agents.
#
# setup-agents NAME... installs the retmux hook of each agent named (claude, codex, pi, omp,
# gemini, agy, opencode) into the agent's own config: a JSON merge with jq (an older retmux line
# goes, other hooks and keys stay) or a copy of a file. A changed file keeps its old content in
# FILE.retmux-backup and is written in place, so a symlink or a hard link stays one. A second run
# changes nothing. A name that is not known or not found fails and changes nothing; a config
# that jq cannot read fails for its agent only. Everything is under a temp HOME with a space in
# its path; the agents are empty scripts on PATH and never run. With no name, it prints a table
# of the agents found (with the state of their hook) and the ones not found, and reads which to
# set up from stdin: numbers or names; no answer sets up none, a bad one fails. Needs jq.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
command -v jq >/dev/null 2>&1 || { echo "agent-setup: jq is not installed, skipped"; exit 0; }
CONTRIB=$(readlink -f ../contrib/agents)
D=$(mktemp -d) || exit 1
H="$D/my home"
TMUX="$TEST_TMUX -f/dev/null -Ltest"

cleanup() { rm -rf "$D"; }
fail() { echo "$1"; cleanup; exit 1; }

# The agents and their configs.
mkdir -p "$D/bin" "$D/dotfiles" "$H/.claude" "$H/.codex" "$H/.pi/agent" "$H/.omp/agent" \
	"$H/.gemini/antigravity-cli" "$H/.config/opencode" || fail "mkdir failed"
for a in claude codex omp gemini agy opencode; do
	printf '#!/bin/sh\nexit 0\n' >"$D/bin/$a" && chmod 755 "$D/bin/$a" || fail "fake $a failed"
done
cat >"$H/.claude/settings.json" <<'EOF2'
{"model":"x","hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"echo other"}]},{"hooks":[{"type":"command","command":"old; retmux set-agent-state -i x"}]}],"Stop":[{"hooks":[{"type":"command","command":"echo stop"}]}]}}
EOF2
cp "$H/.claude/settings.json" "$D/seed-claude.json"
# A settings file can hold tokens: mode 600, which the backup must keep.
chmod 600 "$H/.claude/settings.json" || fail "chmod failed"
printf '{}\n' >"$D/dotfiles/codex-hooks.json"
ln "$D/dotfiles/codex-hooks.json" "$H/.codex/hooks.json" || fail "ln failed"
printf '{"security":{}}\n' >"$D/dotfiles/gemini.json"
ln -s "$D/dotfiles/gemini.json" "$H/.gemini/settings.json" || fail "ln -s failed"
printf '{"plugin":["./other.js"]}\n' >"$H/.config/opencode/tui.jsonc"

export HOME="$H" PATH="$D/bin:/usr/bin:/bin"
unset XDG_CONFIG_HOME CLAUDE_CONFIG_DIR CODEX_HOME

# sums: a checksum of every file under HOME and dotfiles, with its name.
sums() { find "$H" "$D/dotfiles" -type f -exec cksum {} + | sort; }
# same FILE CONTRIB-FILE JQ: the jq expression is true with $c the contrib file.
same() { jq -e --slurpfile c "$CONTRIB/$2" "$3" "$1" >/dev/null || fail "$1: '$3' is not true: $(cat "$1")"; }

$TMUX setup-agents claude codex pi omp gemini agy opencode >"$D/out" 2>&1 ||
	fail "setup-agents failed: $(cat "$D/out")"
grep -qxF 'claude: changed ~/.claude/settings.json (old file: ~/.claude/settings.json.retmux-backup)' "$D/out" ||
	fail "no claude line: $(cat "$D/out")"
grep -qxF 'pi: wrote ~/.pi/agent/extensions/retmux-agent-state.ts' "$D/out" || fail "no pi line: $(cat "$D/out")"
grep -qxF 'Start these agents again: an agent reads its hooks when it starts.' "$D/out" ||
	fail "no restart line: $(cat "$D/out")"

# claude: other keys, other events and other hooks stay; the old retmux line is replaced.
C="$H/.claude/settings.json"
jq -e '.model == "x"' "$C" >/dev/null || fail "claude: model lost"
[ "$(jq -c '.hooks.Stop' "$C")" = '[{"hooks":[{"type":"command","command":"echo stop"}]}]' ] ||
	fail "claude: Stop changed: $(jq -c '.hooks.Stop' "$C")"
[ "$(jq '.hooks.SessionStart | length' "$C")" = 2 ] || fail "claude: SessionStart: $(jq -c .hooks.SessionStart "$C")"
[ "$(jq -r '.hooks.SessionStart[0].hooks[0].command' "$C")" = "echo other" ] || fail "claude: other hook lost"
same "$C" claude-code-settings.json '.hooks.SessionStart[1] == $c[0].hooks.SessionStart[0]'
grep -qF 'old; retmux' "$C" && fail "claude: the old retmux line stayed"
cmp -s "$C.retmux-backup" "$D/seed-claude.json" || fail "claude: the backup is not the old file"
for f in "$C" "$C.retmux-backup"; do
	[ "$(ls -l "$f" | cut -c1-10)" = "-rw-------" ] || fail "claude: $f is not mode 600: $(ls -l "$f")"
done

# codex: a hard link stays a link.
[ "$(ls -l "$D/dotfiles/codex-hooks.json" | awk '{ print $2 }')" = 2 ] || fail "codex: the hard link is gone"
same "$D/dotfiles/codex-hooks.json" codex-hooks.json '.hooks.SessionStart == $c[0].hooks.SessionStart'

# gemini: a symlink stays a symlink.
[ -L "$H/.gemini/settings.json" ] || fail "gemini: the symlink is gone"
same "$D/dotfiles/gemini.json" gemini-settings.json '.security == {} and .hooks.SessionStart == $c[0].hooks.SessionStart'

# agy, opencode, pi, omp.
same "$H/.gemini/config/hooks.json" antigravity-hooks.json '.retmux == $c[0].retmux'
cmp -s "$H/.config/opencode/retmux-tui-session.js" "$CONTRIB/retmux-tui-session.js" || fail "opencode: plugin file"
[ "$(jq -c .plugin "$H/.config/opencode/tui.jsonc")" = '["./other.js","./retmux-tui-session.js"]' ] ||
	fail "opencode: tui.jsonc: $(cat "$H/.config/opencode/tui.jsonc")"
for a in pi omp; do
	cmp -s "$H/.$a/agent/extensions/retmux-agent-state.ts" "$CONTRIB/retmux-agent-state.ts" || fail "$a: extension"
done

# A second run changes nothing.
before=$(sums)
$TMUX setup-agents claude codex pi omp gemini agy opencode >"$D/out" 2>&1 ||
	fail "second setup-agents failed: $(cat "$D/out")"
[ "$(grep -c ': already installed$' "$D/out")" = 7 ] && [ "$(wc -l <"$D/out")" -eq 7 ] ||
	fail "second run said: $(cat "$D/out")"
[ "$(sums)" = "$before" ] || fail "the second run changed files"

# A name that is not known, or an agent that is not found: nothing changes.
$TMUX setup-agents claude nosuch >"$D/out" 2>&1 && fail "setup-agents nosuch worked"
grep -q 'nosuch' "$D/out" || fail "nosuch: $(cat "$D/out")"
rm -f "$H/.omp/agent/extensions/retmux-agent-state.ts" "$D/bin/omp"
rmdir "$H/.omp/agent/extensions" "$H/.omp/agent" "$H/.omp"
before=$(sums)
$TMUX setup-agents gemini omp >"$D/out" 2>&1 && fail "setup-agents of a missing omp worked"
grep -q 'omp: not found' "$D/out" || fail "omp: $(cat "$D/out")"
[ "$(sums)" = "$before" ] || fail "a failed name changed files"

# A tui.jsonc with a comment: jq cannot read it, opencode fails and writes nothing; gemini goes on.
printf '// c\n{"plugin":[]}\n' >"$H/.config/opencode/tui.jsonc"
cp "$H/.config/opencode/tui.jsonc" "$D/tui.jsonc"
rm -f "$H/.config/opencode/retmux-tui-session.js"
$TMUX setup-agents opencode gemini >"$D/out" 2>&1 && fail "setup-agents with a bad tui.jsonc worked"
grep -q '^opencode: failed: ' "$D/out" || fail "opencode: $(cat "$D/out")"
grep -qxF 'gemini: already installed' "$D/out" || fail "gemini: $(cat "$D/out")"
cmp -s "$H/.config/opencode/tui.jsonc" "$D/tui.jsonc" || fail "opencode: tui.jsonc changed"
[ ! -e "$H/.config/opencode/retmux-tui-session.js" ] || fail "opencode: wrote the plugin after a failed merge"

# With no name: the table of the agents found, the ones not found, and a question; the answer is
# read from stdin. A new HOME with only claude and gemini, and a PATH with only their fakes.
H="$D/home 2"
mkdir -p "$D/bin2" "$H/.claude" "$H/.gemini" || fail "mkdir failed"
printf '{}\n' >"$H/.gemini/settings.json"
for a in claude gemini; do
	printf '#!/bin/sh\nexit 0\n' >"$D/bin2/$a" && chmod 755 "$D/bin2/$a" || fail "fake $a failed"
done
export HOME="$H" PATH="$D/bin2:/usr/bin:/bin"
before=$(sums)
$TMUX setup-agents </dev/null >"$D/out" 2>&1 || fail "setup-agents with no answer failed: $(cat "$D/out")"
grep -Eq '^  Agent +Found +retmux hook$' "$D/out" || fail "no header: $(cat "$D/out")"
grep -Eq '^1 claude +~/.claude, claude on PATH +not installed$' "$D/out" || fail "no claude row: $(cat "$D/out")"
grep -Eq '^2 gemini +~/.gemini/settings.json, gemini on PATH +not installed$' "$D/out" ||
	fail "no gemini row: $(cat "$D/out")"
grep -qxF 'Not found: codex, pi, omp, agy, opencode' "$D/out" || fail "no Not found line: $(cat "$D/out")"
grep -qF 'Set up which agents? Numbers or names, "all", Enter for none: ' "$D/out" ||
	fail "no question: $(cat "$D/out")"
[ "$(sums)" = "$before" ] || fail "no answer changed files"
printf '9\n' | $TMUX setup-agents >"$D/out" 2>&1 && fail "the answer 9 worked"
[ "$(sums)" = "$before" ] || fail "the answer 9 changed files"
printf '2\n' | $TMUX setup-agents >"$D/out" 2>&1 || fail "the answer 2 failed: $(cat "$D/out")"
same "$H/.gemini/settings.json" gemini-settings.json '.hooks.SessionStart == $c[0].hooks.SessionStart'
[ ! -e "$H/.claude/settings.json" ] || fail "the answer 2 set up claude"
$TMUX setup-agents </dev/null >"$D/out" 2>&1 || fail "setup-agents failed: $(cat "$D/out")"
grep -Eq '^2 gemini .* installed$' "$D/out" && ! grep -q '^2 gemini .*not installed$' "$D/out" ||
	fail "gemini is not installed in the table: $(cat "$D/out")"

# An empty settings file is an empty JSON object: the hook goes in.
: >"$H/.claude/settings.json"
$TMUX setup-agents claude >"$D/out" 2>&1 || fail "setup-agents of an empty file failed: $(cat "$D/out")"
same "$H/.claude/settings.json" claude-code-settings.json '.hooks.SessionStart == $c[0].hooks.SessionStart'

cleanup
exit 0
