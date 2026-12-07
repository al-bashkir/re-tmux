#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# set -g @bar sessions draws the status line from the segment sessions: a space, the sessions, a
# space. A session that a client is attached to is bold (@bar-sessions-active-style) and has its
# whole name (or [name] with @bar-sessions-active-format bracket); the others have the first
# character of the name (the whole name with @bar-sessions-inactive-format full). The colours are
# @bar-sessions-style (green background, dark text by default) and, while the prefix key is held,
# also @bar-sessions-prefix-style (a yellow background). @bar-sessions-separator is between the
# names and is drawn as it is written: a #, a % and a , in it show as they are, and the name of a
# session with a #, a , and a } in it shows as it is. The sessions are in the order of their
# names, as list-sessions shows them and switch-client -n and -p go. A session that is created
# shows without a key press. A click on a name switches the client to that session. With status 2
# the first line is the bar and the second line is the one of tmux.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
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
	wait_until "$1" '[ "$(row 1)" = "$want" ]'
}
# before TEXT: the codes of the last row up to the first TEXT.
before() { styled_row 1 | sed "s/$1.*//"; }
# last_codes TEXT: the sequences of codes that apply to the first TEXT of the last row (those after the last reset).
last_codes() { before "$1" | sed "s/.*${E}\[0m//" | grep -o "${E}\[[0-9;]*m"; }
# has_code TEXT CODE: the last sequence before TEXT has the code (as 1 or 38;2;40;42;54).
has_code() { last_codes "$1" | grep -q "[[;]$2[;m]"; }
click() { $TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"; }
client_session() { $TMUX display -p -c "$client" '#{client_session}'; }

stop_server $TMUX2
stop_server $TMUX

# The 24 bit colours of the bar reach the outer server as they are.
$TMUX new -d -x80 -y24 -s main cat || fail "new failed"
$TMUX new -d -s work cat || fail "new failed"
$TMUX new -d -s Работа cat || fail "new failed"
$TMUX set -sa terminal-features ',xterm-256color:RGB' || fail "set failed"
$TMUX set -s escape-time 0 || fail "set failed"
$TMUX set -g mouse on || fail "set failed"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)

$TMUX set -g @bar sessions || fail "set failed"
wait_row "no session list at column 0" " main w Р"

# The name that the client is attached to is bold; all the text has the colours of the style.
GREEN=48';'2';'80';'250';'123
DARK=38';'2';'40';'42';'54
has_code main 1 || fail "main is not bold"
has_code main "$DARK" || fail "main has no dark text"
has_code main "$GREEN" || fail "main has no green background"
has_code w 1 && fail "w is bold"
has_code w "$DARK" || fail "w has no dark text"
has_code w "$GREEN" || fail "w has no green background"
# The row after the last space has the colour of the bar again.
[ "$(styled_row 1 | sed 's/.*Р//' | grep -c "$GREEN")" = 0 ] || fail "the green runs to the end"

# bracket
$TMUX set -g @bar-sessions-active-format bracket || fail "set failed"
wait_row "no [main]" " [main] w Р"
$TMUX set -gu @bar-sessions-active-format || fail "set failed"
wait_row "main is not plain again" " main w Р"

# full
$TMUX set -g @bar-sessions-inactive-format full || fail "set failed"
wait_row "no whole names" " main work Работа"
$TMUX set -gu @bar-sessions-inactive-format || fail "set failed"
wait_row "the first characters are not back" " main w Р"

# The active style none gives a plain name.
$TMUX set -g @bar-sessions-active-style none || fail "set failed"
wait_until "main is bold" '! has_code main 1'
has_code main "$GREEN" || fail "main has no green background without the style"
$TMUX set -g @bar-sessions-active-style 'bold,fg=red' || fail "set failed"
wait_until "main is not red and bold" 'has_code main 1 && has_code main 31'
$TMUX set -gu @bar-sessions-active-style || fail "set failed"
wait_until "main is not bold" 'has_code main 1 && has_code main "$DARK"'

# The separator is drawn as it is written.
$TMUX set -g @bar-sessions-separator '#[x]%,}' || fail "set failed"
wait_row "the separator is not literal" ' main#[x]%,}w#[x]%,}Р'
$TMUX set -g @bar-sessions-separator '#' || fail "set failed"
wait_row "a # is not one #" " main#w#Р"
$TMUX set -g @bar-sessions-separator '##' || fail "set failed"
wait_row "## is not two #" " main##w##Р"
$TMUX set -g @bar-sessions-separator '%H' || fail "set failed"
wait_row "a %H is not literal" " main%Hw%HР"
$TMUX set -g @bar-sessions-separator ' | ' || fail "set failed"
wait_row "the separator | is not shown" " main | w | Р"
$TMUX set -gu @bar-sessions-separator || fail "set failed"
wait_row "the separator is not a space again" " main w Р"

# The sessions are in the order of their names (as list-sessions shows them and switch-client -n
# and -p go), not in the order they were made: K, made last, is first, and before main.
$TMUX new -d -s K cat || fail "new failed"
wait_row "K is not first" " K main w Р"
$TMUX switch-client -c "$client" -p || fail "switch-client -p failed"
[ "$(client_session)" = K ] || fail "switch-client -p went to $(client_session), not K"
$TMUX switch-client -c "$client" -t main || fail "switch-client failed"
$TMUX kill-session -t K || fail "kill-session failed"
wait_row "K stays" " main w Р"

# A name with a #, a , and a } shows as it is, and the loop goes on.
$TMUX set -g @bar-sessions-inactive-format full || fail "set failed"
$TMUX new -d -s 'a#b,c}' cat || fail "new failed"
wait_until "the name is not literal" 'row 1 | grep -q "^ a#b,c} "'
row 1 | grep -q " main " || fail "main is lost"
row 1 | grep -q " work " || fail "work is lost"
row 1 | grep -q " Работа" || fail "Работа is lost"
$TMUX kill-session -t 'a#b,c}' || fail "kill-session failed"
$TMUX set -gu @bar-sessions-inactive-format || fail "set failed"
wait_row "the session is not gone" " main w Р"

# A new session shows without a key press.
$TMUX new -d -s new cat || fail "new failed"
wait_row "no n for the new session" " main n w Р"
$TMUX kill-session -t new || fail "kill-session failed"
wait_row "n stays" " main w Р"

# A rename shows too.
$TMUX rename-session -t work zork || fail "rename-session failed"
wait_row "no z after the rename" " main z Р"
$TMUX rename-session -t zork work || fail "rename-session failed"
wait_row "no w after the rename back" " main w Р"

# A click on the w switches the client to work: the w has the column 7 of the row 24.
click 7 24
wait_until "the client is not in work" '[ "$(client_session)" = work ]'
wait_until "w is not bold" 'has_code w 1'
has_code main 1 && fail "main is bold in work"
$TMUX switch-client -c "$client" -t main || fail "switch-client failed"
wait_until "main is not bold again" 'has_code main 1'

# The prefix key changes the colour of the background; the first key of a key that is not bound
# ends the prefix.
YELLOW=48';'2';'241';'250';'140
$TMUX2 send-keys C-b
wait_until "no yellow background with the prefix" 'has_code main "$YELLOW"'
has_code w "$YELLOW" || fail "w has no yellow background with the prefix"
$TMUX2 send-keys Escape
wait_until "the green background is not back" 'has_code main "$GREEN"'
$TMUX set -g @bar-sessions-prefix-style bg=colour196 || fail "set failed"
$TMUX2 send-keys C-b
wait_until "no red background with the prefix" 'has_code main "48;5;196"'
$TMUX2 send-keys Escape
wait_until "the green background is not back again" 'has_code main "$GREEN"'

# With two status lines the bar is the first one, the other line is the one of tmux.
$TMUX set -g status 2 || fail "set failed"
$TMUX set -g 'status-format[1]' 'LINE TWO' || fail "set failed"
wait_until "the second line is not tmux's" '[ "$(row 1)" = "LINE TWO" ]'
wait_until "the bar is not the first line" '[ "$(row 2)" = " main w Р" ]'

cleanup
exit 0
