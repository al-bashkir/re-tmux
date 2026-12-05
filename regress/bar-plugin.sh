#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# A word of @bar that has the option @bar-plugin-<word>-command is a command segment: the server
# runs the command in the background (/bin/sh, the directory of the session, one process for each
# word and expanded command, however many clients show it) and the bar shows its output as a block
# (the style is @bar-plugin-<word>-style, the interval between two starts is
# @bar-plugin-<word>-interval, the output is text unless @bar-plugin-<word>-format is on). The
# output is that of #(): the latest full line while the command runs, the first line at the end.
# The bar never waits for a command. An entry that no bar showed for a time (60 s; the seam
# RETMUX_TEST_BAR_TIDY gives it in seconds) is removed and its process is stopped.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
TMUX3="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest3"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
mkdir "$D/d1" "$D/d2" || exit 1
cleanup() {
	stop_server $TMUX3
	stop_server $TMUX2
	stop_server $TMUX
	for f in "$D"/*; do [ -d "$f" ] || rm -f "$f"; done
	b="$D/sys/class/power_supply"
	rm -f "$b/BAT0/capacity" "$b/BAT0/status"
	rmdir "$b/BAT0" "$b" "$D/sys/class" "$D/sys" "$D/d1" "$D/d2" "$D"
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -ep -t0 2>&1 | tr '\033' E)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

E=$(printf '\033')
# row N: the row N of the screen counted from the bottom (1 is the last one), without the codes
# and the spaces at the end. styled_row N: the same with the codes.
row() { $TMUX2 capture-pane -p -t0 | tail -n "$1" | head -n 1 | sed 's/ *$//'; }
styled_row() { $TMUX2 capture-pane -ep -t0 | tail -n "$1" | head -n 1; }
# wait_row MESSAGE TEXT: wait until the bar (the last row) is TEXT.
wait_row() {
	want=$2
	wait_until "$1 (want: $2)" '[ "$(row 1)" = "$want" ]'
}
# colour KIND TEXT NTH: the last code of the kind (38 is the text colour, 48 the background) before
# the NTH TEXT of the last row.
colour() {
	styled_row 1 | awk -v t="$2" -v n="$3" '{
		pos = 0
		for (i = 0; i < n; i++) { p = index(substr($0, pos + 1), t); if (p == 0) exit; pos += p + length(t) - 1 }
		print substr($0, 1, pos - length(t))
	}' | grep -o "${E}\[$1;[0-9;]*m" | tail -n 1 | tr '\033' E
}
# colours_are TEXT NTH FG BG: the NTH TEXT has the text colour colourFG and the background colourBG.
colours_are() {
	[ "$(colour 38 "$1" "$2")" = "E[38;5;$3m" ] && [ "$(colour 48 "$1" "$2")" = "E[48;5;$4m" ]
}

# start_servers ENV...: the server (with the variables) and an outer client that attaches to it.
start_servers() {
	stop_server $TMUX3
	stop_server $TMUX2
	stop_server $TMUX
	env "$@" $TMUX new -d -x120 -y24 -s main -c "$D/d1" cat || fail "new failed"
	$TMUX set -s escape-time 0 || fail "set failed"
	$TMUX set -g status-interval 1 || fail "set failed"
	# The colours are numbers from the 256 colours, so a check reads them as they are.
	$TMUX set -g @bar-style bg=colour236,fg=colour253 || fail "set failed"
	$TMUX2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
		fail "new failed"
	wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
}

mkdir -p "$D/sys/class/power_supply/BAT0" || exit 1
echo 87 >"$D/sys/class/power_supply/BAT0/capacity"
echo Discharging >"$D/sys/class/power_supply/BAT0/status"

start_servers RETMUX_TEST_SYSROOT="$D"

# A command segment: the output with a space on each side, in the default colours of a plugin
# (the explicit style with the same colours gives the same codes), then in the colours of the style.
$TMUX set -g @bar x || fail "set failed"
$TMUX set -g @bar-plugin-x-command 'echo hi' || fail "set failed"
wait_row "the output of the command is not shown" " hi"
$TMUX set -g @bar-plugin-x-style 'bg=#8be9fd,fg=#282a36' || fail "set failed"
sleep 1.2
explicit="$(colour 38 hi 1) $(colour 48 hi 1)"
$TMUX set -gu @bar-plugin-x-style || fail "set failed"
sleep 1.2
[ "$explicit" = "$(colour 38 hi 1) $(colour 48 hi 1)" ] || fail "the default colours are not the cyan on gray: $explicit"
[ -n "$(colour 48 hi 1)" ] || fail "the block has no background"
$TMUX set -g @bar-plugin-x-style bg=colour60,fg=colour231 || fail "set failed"
wait_until "the style is not used" 'colours_are hi 1 231 60'

# Joins with @bar-powerline on: the colour of the left block on the colour of the right one.
$TMUX set -g @bar-powerline on || fail "set failed"
$TMUX set -g @bar-separator-left '>' || fail "set failed"
$TMUX set -g @bar "x y" || fail "set failed"
$TMUX set -g @bar-plugin-y-command 'echo yo' || fail "set failed"
$TMUX set -g @bar-plugin-y-style bg=colour208,fg=colour17 || fail "set failed"
$TMUX set -g @bar-plugin-x-style bg=colour205,fg=colour16 || fail "set failed"
wait_row "the joins are not drawn" " hi > yo >"
colours_are '>' 1 205 208 || fail "the first join has not the colours (205 on 208)"
colours_are '>' 2 208 236 || fail "the last join has not the colours (208 on 236)"
# A command with no output draws no block and no join.
$TMUX set -g @bar-plugin-y-command 'true' || fail "set failed"
wait_row "a command with no output has a block" " hi >"
colours_are '>' 1 205 236 || fail "the join to the bar has not the colours (205 on 236)"
$TMUX set -g @bar "y" || fail "set failed"
wait_row "a command with no output is not nothing" ""
$TMUX set -gu @bar-powerline || fail "set failed"
$TMUX set -gu @bar-plugin-y-command || fail "set failed"

# The interval: a counter file that the command bumps. With interval 1 the number grows, with
# interval 0 the command runs once.
$TMUX set -g @bar x || fail "set failed"
$TMUX set -g @bar-plugin-x-interval 1 || fail "set failed"
$TMUX set -g @bar-plugin-x-command "n=\$(cat $D/c1 2>/dev/null || echo 0); n=\$((n + 1)); echo \$n >$D/c1; echo \$n" ||
	fail "set failed"
wait_row "the counter is not 1" " 1"
wait_until "the counter does not grow" '[ "$(row 1 | tr -d " ")" -ge 3 ] 2>/dev/null'
$TMUX set -g @bar-plugin-x-interval 0 || fail "set failed"
$TMUX set -g @bar-plugin-x-command "n=\$(cat $D/c2 2>/dev/null || echo 0); n=\$((n + 1)); echo \$n >$D/c2; echo \$n" ||
	fail "set failed"
wait_row "the counter of interval 0 is not 1" " 1"
sleep 3
[ "$(row 1)" = " 1" ] && [ "$(cat "$D/c2")" = 1 ] || fail "a command of interval 0 runs again: $(cat "$D/c2")"
# A value that is not a number is 0 too.
$TMUX set -g @bar-plugin-x-interval soon || fail "set failed"
$TMUX set -g @bar-plugin-x-command "n=\$(cat $D/c3 2>/dev/null || echo 0); n=\$((n + 1)); echo \$n >$D/c3; echo \$n" ||
	fail "set failed"
wait_row "the counter of a bad interval is not 1" " 1"
sleep 2.5
[ "$(cat "$D/c3")" = 1 ] || fail "a command of a bad interval runs again: $(cat "$D/c3")"
$TMUX set -gu @bar-plugin-x-interval || fail "set failed"

# A slow command does not stop the bar: the other segment shows at once, the late text later.
$TMUX set -g @bar "x y" || fail "set failed"
$TMUX set -g @bar-plugin-x-command 'echo now' || fail "set failed"
$TMUX set -g @bar-plugin-y-command 'sleep 3; echo late' || fail "set failed"
$TMUX set -g @bar-plugin-y-style bg=colour208,fg=colour17 || fail "set failed"
wait_row "the quick segment waits for the slow one" " now"
wait_row "the late text is not shown" " now  late"
$TMUX set -gu @bar-plugin-y-command || fail "set failed"

# The directory of the session, and the directory of the active pane when the command says so
# (a path is quoted with q: for the shell). Each expanded command is an entry of its own.
$TMUX set -g @bar x || fail "set failed"
$TMUX set -g @bar-plugin-x-command 'pwd' || fail "set failed"
wait_row "the directory of the session is not shown" " $D/d1"
$TMUX set -g @bar-plugin-x-command 'cd #{q:pane_current_path} && pwd' || fail "set failed"
$TMUX new-window -d -c "$D/d2" cat || fail "new-window failed"
wait_row "the directory of the first pane is not shown" " $D/d1"
$TMUX select-window -t :1 || fail "select-window failed"
wait_row "the directory of the other pane is not shown" " $D/d2"
$TMUX select-window -t :0 || fail "select-window failed"
wait_row "the directory of the first pane is not back" " $D/d1"
$TMUX kill-window -t :1 || fail "kill-window failed"

# The command is a format: #{session_name} is the name of the session.
$TMUX set -g @bar-plugin-x-command 'echo #{session_name}' || fail "set failed"
wait_row "the session name is not expanded" " main"
# A % in the command is not strftime.
$TMUX set -g @bar-plugin-x-command 'printf "%s\n" 100%' || fail "set failed"
wait_row "a percent in the command is changed" " 100%"

# The output is text: a style, a #(, a #{ , a % and the other characters of a format show as they
# are, and nothing runs. With -format on the output is a format: only the styles act.
printf '#[fg=colour1]x%%\n' >"$D/o1"
$TMUX set -g @bar-plugin-x-command "cat $D/o1" || fail "set failed"
wait_row "the output is not literal" " #[fg=colour1]x%"
! styled_row 1 | grep -q "${E}\[31m" || fail "the output has a style"
$TMUX set -g @bar-plugin-x-format on || fail "set failed"
wait_row "the style is not used" " x%"
# Colour 1 is the code 31.
styled_row 1 | grep -q "${E}\[31mx%" || fail "the style of the output is not colour 1"
$TMUX set -gu @bar-plugin-x-format || fail "set failed"
printf '#(touch %s) #{session_name} a,b}c%%d\n' "$D/pwned" >"$D/o2"
$TMUX set -g @bar-plugin-x-command "cat $D/o2" || fail "set failed"
wait_row "the output with a #( is not literal" " #(touch $D/pwned) #{session_name} a,b}c%d"
$TMUX set -g @bar-plugin-x-format on || fail "set failed"
wait_row "the output with a #( is not expanded" "  main a,b}c%d"
sleep 2.5
[ ! -e "$D/pwned" ] || fail "a #( in the output ran a command"
$TMUX set -gu @bar-plugin-x-format || fail "set failed"
# An ESC is not drawn: the rest of its code is text, and nothing changes colour.
printf 'a\033[31mb\n' >"$D/o4"
$TMUX set -g @bar-plugin-x-command "cat $D/o4" || fail "set failed"
wait_row "an ESC changes the bar" " a[31mb"
! styled_row 1 | grep -q "${E}\[31m" || fail "an ESC in the output changed the colour"
# A NUL ends the text.
printf 'ab\0cd\n' >"$D/o3"
$TMUX set -g @bar-plugin-x-command "cat $D/o3" || fail "set failed"
wait_row "a NUL does not end the text" " ab"

# A command that prints lines and does not end: each new line is shown, and the process is not
# started again.
$TMUX set -g @bar-plugin-x-command "echo \$\$ >>$D/loops; i=0; while :; do i=\$((i + 1)); echo \$i; sleep 0.2; done" ||
	fail "set failed"
wait_until "the number does not grow" '[ "$(row 1 | tr -d " ")" -ge 10 ] 2>/dev/null'
[ "$(wc -l <"$D/loops")" -eq 1 ] || fail "the loop started again"

# A command that is a word of the bar wins over the word: the source of the word is not used.
$TMUX set -g @bar battery || fail "set failed"
$TMUX set -gu @bar-plugin-x-command || fail "set failed"
wait_row "the battery is not shown" " ♥87%"
$TMUX set -g @bar-plugin-battery-command 'echo mine' || fail "set failed"
wait_row "the command does not win over the word" " mine"
$TMUX set -g @bar-plugin-battery-command '' || fail "set failed"
wait_row "an empty command is not no command" " ♥87%"
# The words that are the structure of the bar are never commands.
$TMUX set -g @bar-plugin-sessions-command 'echo mine' || fail "set failed"
$TMUX set -g @bar "sessions" || fail "set failed"
wait_until "sessions is a command" '[ "$(row 1)" != " mine" ] && row 1 | grep -q main'
$TMUX set -gu @bar-plugin-sessions-command || fail "set failed"

# The word and its options go: no error, and the bar is drawn without them.
$TMUX set -g @bar "x" || fail "set failed"
$TMUX set -g @bar-plugin-x-command 'echo here' || fail "set failed"
wait_row "the command is not shown" " here"
$TMUX set -gu @bar-plugin-x-command || fail "set failed"
wait_row "a word with no command is not skipped" ""
$TMUX set -g @bar-plugin-x-command 'echo here' || fail "set failed"
wait_row "the command is not back" " here"
$TMUX set -g @bar "sessions" || fail "set failed"
wait_until "the word is still shown" 'row 1 | grep -q main'
[ "$($TMUX display -p ok)" = ok ] || fail "the server does not answer"

# Two clients show one entry: the command runs once.
$TMUX set -g @bar x || fail "set failed"
$TMUX set -g @bar-plugin-x-interval 0 || fail "set failed"
$TMUX set -g @bar-plugin-x-command "echo run >>$D/runs; echo shared" || fail "set failed"
wait_row "the output is not shown" " shared"
$TMUX3 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the second client did not attach" '[ "$($TMUX list-clients | wc -l)" -eq 2 ]'
wait_until "the second client has no output" '[ "$($TMUX3 capture-pane -p -t0 | tail -n 1 | sed "s/ *$//")" = " shared" ]'
sleep 2
[ "$(wc -l <"$D/runs")" -eq 1 ] || fail "two clients ran the command $(wc -l <"$D/runs") times"
stop_server $TMUX3

# The tidy: a short age (2 s) for an entry that no bar shows. The process of a command that is
# not in @bar any more stops, and so does the one of a command that changed. The text of the word
# stays while the new command has no output. A command that prints with no end of line and does
# not end must not stall the server nor fill its memory.
start_servers RETMUX_TEST_SYSROOT="$D" RETMUX_TEST_BAR_TIDY=2
$TMUX set -g @bar x || fail "set failed"
$TMUX set -g @bar-plugin-x-command "echo \$\$ >$D/pid1; echo first; sleep 100" || fail "set failed"
wait_row "the first text is not shown" " first"
pid1=$(cat "$D/pid1")
kill -0 "$pid1" || fail "the command does not run"
$TMUX set -g @bar-plugin-x-command 'sleep 4; echo second' || fail "set failed"
sleep 2
[ "$(row 1)" = " first" ] || fail "the text of the word is not kept: $(row 1)"
wait_until "the old command still runs" '! kill -0 "$pid1" 2>/dev/null'
wait_row "the new text is not shown" " second"
$TMUX set -g @bar-plugin-x-command "echo \$\$ >$D/pid2; while :; do echo tick; sleep 1; done" || fail "set failed"
wait_row "the loop is not shown" " tick"
pid2=$(cat "$D/pid2")
$TMUX set -g @bar sessions || fail "set failed"
wait_until "the loop still runs when its word is gone" '! kill -0 "$pid2" 2>/dev/null'
[ "$($TMUX display -p ok)" = ok ] || fail "the server does not answer"
# No end of line, no end: the server answers, and its memory stays small.
$TMUX set -g @bar x || fail "set failed"
$TMUX set -g @bar-plugin-x-command "echo \$\$ >$D/pid3; yes | tr -d '\\n' | head -c 1000000000" || fail "set failed"
wait_until "the flood did not start" '[ -s "$D/pid3" ]'
sleep 1.5
server=$($TMUX display -p '#{pid}')
wait_until "the server does not answer" '[ "$($TMUX display -p ok)" = ok ]'
kb=$(sed -n 's/^VmRSS:[^0-9]*\([0-9]*\).*/\1/p' "/proc/$server/status")
[ "$kb" -lt 200000 ] || fail "the server has $kb kB"
$TMUX set -g @bar sessions || fail "set failed"
wait_until "the flood still runs" '! kill -0 "$(cat "$D/pid3")" 2>/dev/null'
[ "$($TMUX display -p ok)" = ok ] || fail "the server does not answer"

cleanup
exit 0
