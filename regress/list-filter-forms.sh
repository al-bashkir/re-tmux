#!/bin/sh

# list-sessions, list-windows, list-panes and list-buffers: the default
# templates (also for -a and -s), -F, and -f (a filter is true when its
# expansion is not empty and not "0"), with a target session or window.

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

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# run ARGS...: the output of a command that must work, lines joined by "|".
run()
{
	out=$($TMUX "$@" 2>&1) || fail "$*: failed: $out"
	[ -z "$out" ] || printf '%s\n' "$out" | tr '\n' '|'
}

$TMUX new-session -d -s a -n a0 -x 80 -y 24 sleep 100 || fail "new-session a failed"
$TMUX new-window -d -t a: -n a1 sleep 100 || fail "new-window failed"
$TMUX split-window -d -t a:a1 sleep 100 || fail "split-window failed"
$TMUX new-session -d -s b -n b0 -x 80 -y 24 sleep 100 || fail "new-session b failed"
$TMUX set-buffer -b buf1 one || fail "set-buffer failed"
$TMUX set-buffer -b buf2 'two words' || fail "set-buffer failed"

# list-sessions: the default template (the time of the creation is cut out).
default=$(run list-sessions | sed -e 's/created [^)]*)/created T)/g')
want "ls default" "$default" "a: 2 windows (created T)|b: 1 windows (created T)|"
want "ls -F" "$(run list-sessions -F '#{session_name}:#{line}')" "a:0|b:1|"
want "ls -f name" "$(run list-sessions -F '#{session_name}' -f '#{==:#{session_name},b}')" "b|"
want "ls -f 0" "$(run list-sessions -F '#{session_name}' -f 0)" ""
want "ls -f empty" "$(run list-sessions -F '#{session_name}' -f '')" ""
want "ls -f 00" "$(run list-sessions -F '#{session_name}' -f 00)" "a|b|"
want "ls -f 1" "$(run list-sessions -F '#{session_name}' -f 1)" "a|b|"
want "ls -F empty" "$(run list-sessions -F '')" ""

# list-windows: a session; -a (the session name in the default template).
want "lsw default" "$(run list-windows -t a | sed -e 's/ \[layout [^|]*\] @/ [layout L] @/g')" \
	"0: a0* (1 panes) [80x24] [layout L] @0 (active)|1: a1 (2 panes) [80x24] [layout L] @1|"
want "lsw default b" "$(run list-windows -t b | sed -e 's/ \[layout [^|]*\] @/ [layout L] @/g')" \
	"0: b0* (1 panes) [80x24] [layout L] @2 (active)|"
want "lsw -a default" "$(run list-windows -a)" \
	"a:0: a0* (1 panes) [80x24] |a:1: a1 (2 panes) [80x24] |b:0: b0* (1 panes) [80x24] |"
want "lsw -a -F" "$(run list-windows -a -F '#{session_name}#{window_index}')" "a0|a1|b0|"
want "lsw -f" "$(run list-windows -t a -F '#{window_name}' -f '#{==:#{window_panes},2}')" "a1|"
want "lsw -a -f" "$(run list-windows -a -F '#{window_name}' -f '#{!=:#{session_name},a}')" "b0|"
want "lsw -f 0" "$(run list-windows -a -F '#{window_name}' -f 0)" ""

# list-panes: -t window, -s session, -a server.
norm() { sed -e 's/, [0-9]* bytes\]/, N bytes]/g'; }
want "lsp default" "$(run list-panes -t a:a1 | norm)" \
	"0: [80x12] [history 0/2000, N bytes] %1 (active)|1: [80x11] [history 0/2000, N bytes] %2|"
want "lsp -s default" "$(run list-panes -s -t a | norm)" \
	"0.0: [80x24] [history 0/2000, N bytes] %0 (active)|1.0: [80x12] [history 0/2000, N bytes] %1 (active)|1.1: [80x11] [history 0/2000, N bytes] %2|"
want "lsp -a default" "$(run list-panes -a | norm)" \
	"a:0.0: [80x24] [history 0/2000, N bytes] %0 (active)|a:1.0: [80x12] [history 0/2000, N bytes] %1 (active)|a:1.1: [80x11] [history 0/2000, N bytes] %2|b:0.0: [80x24] [history 0/2000, N bytes] %3 (active)|"
want "lsp -f" "$(run list-panes -s -t a -F '#{pane_id}' -f '#{==:#{pane_index},1}')" "%2|"
want "lsp -a -f" "$(run list-panes -a -F '#{pane_id}' -f '#{==:#{session_name},b}')" "%3|"
want "lsp -F" "$(run list-panes -t a:a1 -F '#{pane_index}')" "0|1|"

# list-buffers: the default template, -F and -f.
want "lsb default" "$(run list-buffers)" 'buf2: 9 bytes: "two words"|buf1: 3 bytes: "one"|'
want "lsb -F" "$(run list-buffers -F '#{buffer_name}=#{buffer_size}')" "buf2=9|buf1=3|"
want "lsb -f" "$(run list-buffers -F '#{buffer_name}' -f '#{==:#{buffer_size},3}')" "buf1|"
want "lsb -f 0" "$(run list-buffers -F '#{buffer_name}' -f 0)" ""
want "lsb -O name" "$(run list-buffers -F '#{buffer_name}' -O name)" "buf1|buf2|"
want "lsb -O name -r" "$(run list-buffers -F '#{buffer_name}' -O name -r)" "buf2|buf1|"

exit 0
