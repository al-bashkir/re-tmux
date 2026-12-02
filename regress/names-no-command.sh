#!/bin/sh

# A window name, a session name or a pane title can never run a command or
# expand a format, whatever its source (escape sequences OSC 2, APC, OSC 7 and
# ESC k from a program in the pane, automatic-rename, rename-window, new-window
# -n, new-session -s/-n, rename-session) and wherever it is shown (status line,
# pane border, choose-tree, display-message, list-*). #( is changed to _( in a
# name from a program; #[ is kept (a style, tmux 96899dc527); #{ is only text.
# The command in the names prints PWNED if it runs; its text has no PWNED.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

DIR=$(mktemp -d) || exit 1
trap 'rm -rf "$DIR"' 0 1 15
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

CMD="#(echo PWNE''D)"
LIT="_(echo PWNE''D)"
FMT='#{session_name}'
export CMD FMT

# The program of the automatic-rename window is a copy of sleep with CMD as its name.
cp /bin/sleep "$DIR/$CMD" || fail "cannot copy sleep"

# What a program in a pane writes: OSC 2 title, OSC 7 path, ESC k name, APC title.
cat >"$DIR/osc.sh" <<'EOF'
sleep 1
printf '\033]2;T0 %s %s #[fg=red]\007' "$CMD" "$FMT"
printf '\033]7;/p0 %s %s\007' "$CMD" "$FMT"
printf '\033kK0 %s %s\033\\' "$CMD" "$FMT"
exec sleep 100
EOF
cat >"$DIR/apc.sh" <<'EOF'
sleep 1
printf '\033_T1 %s %s #[fg=blue]\033\\' "$CMD" "$FMT"
exec sleep 100
EOF

$TMUX new -d -x118 -y30 -s main -n w0 "sh $DIR/osc.sh" || exit 1
$TMUX set -g allow-set-title on || exit 1
$TMUX set -g allow-rename on || exit 1
$TMUX set -g automatic-rename off || exit 1
$TMUX set -g status-interval 1 || exit 1
$TMUX set -g status-left-length 40 || exit 1
$TMUX set -g status-right-length 80 || exit 1
$TMUX set -g status-right 'R:#{pane_title}|#{pane_path}' || exit 1
$TMUX set -g pane-border-status top || exit 1
$TMUX set -g pane-border-format 'B:#{pane_title}' || exit 1
$TMUX split-window -d "sh $DIR/apc.sh" || exit 1
# A window named by automatic-rename from the name of its program (window 1).
$TMUX new-window -d -n auto "\"$DIR/$CMD\" 100" || exit 1
$TMUX set -w -t main:1 automatic-rename on || exit 1
# Names from commands: the ## is a # in the expanded argument, so the name has CMD in it.
$TMUX new-window -d -n "#$CMD" 'sleep 100' || exit 1
$TMUX new-window -d 'sleep 100' || exit 1
$TMUX rename-window -t main:3 "#$FMT-#$CMD" || exit 1
$TMUX new-session -d -s "#$CMD" -n "#$FMT" 'sleep 100' || exit 1
$TMUX new-session -d -s other 'sleep 100' || exit 1
$TMUX rename-session -t other "#$FMT#$CMD" || exit 1

$TMUX2 new -d -x118 -y34 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" || fail "no outer client"

# Wait for the names from the programs.
i=0
while [ $i -lt 50 ]; do
	$TMUX list-windows -t main -F '#W' | grep -q '^_(' &&
	    $TMUX list-panes -t main:0 -F '#{pane_title}' | grep -q '^T1' && break
	sleep 0.2
	i=$((i + 1))
done
sleep 2

screen() { $TMUX2 capture-pane -p -t a; }
no_run() {
	case "$1" in *PWNED*) fail "a command ran: $2";; esac
}
has() {
	case "$1" in *"$2"*) ;; *) fail "$3: no '$2' in: $1";; esac
}
check() { [ "$1" = "$2" ] || fail "$3: '$1' (wanted '$2')"; }

# The status line and the pane borders show the names and titles as text.
out=$(screen)
no_run "$out" "status line or pane border"
has "$out" "$LIT" "screen"
has "$out" '#{session_name}' "screen"

# Every command that prints a name or title.
for fmt in '#{window_name}' '#{pane_title}' '#{pane_path}' '#{session_name}' '#W|#T|#S|#{pane_current_path}'; do
	for cmd in "list-windows -a -F" "list-panes -a -F" "list-sessions -F"; do
		got=$($TMUX $cmd "$fmt") || fail "$cmd $fmt"
		no_run "$got" "$cmd $fmt"
	done
	got=$($TMUX display-message -p -t main:0.0 "$fmt")
	no_run "$got" "display-message $fmt"
done
sleep 2
no_run "$(screen)" "after the list commands"

# choose-tree with the names in the default format and the preview.
$TMUX choose-tree -t main:0.0 || fail "choose-tree"
sleep 1
tree=$(screen)
no_run "$tree" "choose-tree"
has "$tree" "$LIT" "choose-tree"
$TMUX send-keys -t main:0.0 q
sleep 0.5

# The names are what the programs sent, with #( changed.
check "$($TMUX display -p -t main:0.0 '#{pane_title}')" "T0 $LIT #{session_name} #[fg=red]" "OSC 2 title"
check "$($TMUX display -p -t main:0.1 '#{pane_title}')" "T1 $LIT #{session_name} #[fg=blue]" "APC title"
check "$($TMUX display -p -t main:0.0 '#{pane_path}')" "/p0 $LIT #{session_name}" "OSC 7 path"
check "$($TMUX display -p -t main:0 '#{window_name}')" "K0 $LIT #{session_name}" "ESC k"
check "$($TMUX display -p -t main:1 '#{window_name}' | cut -c1-2)" '_(' "automatic-rename"

# Control: the same text in an option of the user is a format and runs.
$TMUX set -g status-left "$CMD" || fail "set status-left"
sleep 4
case "$(screen)" in *PWNED*) ;; *) fail "control: the command in status-left did not run";; esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
