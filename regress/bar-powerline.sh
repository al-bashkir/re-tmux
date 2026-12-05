#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# With @bar-powerline on, the bar puts a join glyph between two segments whose backgrounds differ:
# @bar-separator-left in the left and the centre group (its colour is the background of the segment
# before it, on the background of the next), @bar-separator-right in the right group (its colour is
# the background of the next segment, on the one before). A group that meets the free space joins
# the background of the bar; no glyph is at the edges of the screen, none next to status-left or
# status-right, none between two backgrounds that are the same. The current tab has a join on each
# side against the tabs. A glyph is drawn as it is written (a #, a %, a , and a } show as they
# are). With @bar-powerline off (the default) there is no glyph.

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
# srow: the bar (the last row) with each run of 4 or more spaces (the free space) as one ~.
srow() { row 1 | sed 's/    */~/'; }
# wait_row MESSAGE TEXT: wait until the bar is TEXT (as srow shows it).
wait_row() {
	want=$2
	wait_until "$1" '[ "$(srow)" = "$want" ]'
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
# join_is TEXT NTH FG BG: the NTH TEXT has the text colour colourFG and the background colourBG.
join_is() {
	[ "$(colour 38 "$1" "$2")" = "E[38;5;$3m" ] && [ "$(colour 48 "$1" "$2")" = "E[48;5;$4m" ]
}

stop_server $TMUX2
stop_server $TMUX

$TMUX new -d -x80 -y24 -s main -n nvim cat || fail "new failed"
$TMUX new-window -d -n zsh cat || fail "new-window failed"
$TMUX select-window -t main:1 || fail "select-window failed"
$TMUX set -s escape-time 0 || fail "set failed"
$TMUX set -g status-right RIGHT || fail "set failed"
$TMUX set -g status-left LEFT || fail "set failed"
# The colours are numbers from the 256 colours, so a check reads them as they are.
$TMUX set -g @bar-style bg=colour236,fg=colour253 || fail "set failed"
$TMUX set -g @bar-sessions-style bg=colour22,fg=colour15 || fail "set failed"
$TMUX set -g @bar-windows-style bg=colour24,fg=colour15 || fail "set failed"
$TMUX set -g @bar-windows-current-style bg=colour33,fg=colour15 || fail "set failed"
$TMUX set -g @bar-separator-left '>' || fail "set failed"
$TMUX set -g @bar-separator-right '<' || fail "set failed"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'

# Off (the default): no glyph.
$TMUX set -g @bar "sessions windows fill status-right" || fail "set failed"
wait_row "the bar is not drawn" " main  0 nvim-  1 zsh*~RIGHT"

# On: a glyph between the sessions and the tabs, around the current tab, and where the tabs meet
# the free space. None next to status-right.
$TMUX set -g @bar-powerline on || fail "set failed"
wait_row "no joins" " main > 0 nvim- > 1 zsh* >>~RIGHT"
join_is '>' 1 22 24 || fail "the join of the sessions and the tabs has not the colours (22 on 24): $(colour 38 '>' 1) $(colour 48 '>' 1)"
join_is '>' 2 24 33 || fail "the join before the current tab has not the colours (24 on 33)"
join_is '>' 3 33 24 || fail "the join after the current tab has not the colours (33 on 24)"
join_is '>' 4 24 236 || fail "the join to the bar has not the colours (24 on 236)"
# The text of the tabs has the colours of the tabs again after a glyph.
[ "$(colour 48 nvim 1)" = "E[48;5;24m" ] || fail "nvim has not the background of the tabs"
[ "$(colour 48 zsh 1)" = "E[48;5;33m" ] || fail "zsh has not the current background"
row 1 | grep -q "<" && fail "a glyph of the right group is in the left group"

# Off again.
$TMUX set -g @bar-powerline off || fail "set failed"
wait_row "the glyphs are not gone" " main  0 nvim-  1 zsh*~RIGHT"
$TMUX set -gu @bar-powerline || fail "set failed"
wait_row "the glyphs are not gone without the option" " main  0 nvim-  1 zsh*~RIGHT"

# The right group: the glyph points left, its colour is the background of the next segment, on the
# one before it; the bar is before the first segment of the group.
$TMUX set -g @bar-powerline on || fail "set failed"
$TMUX set -g @bar "status-left fill sessions" || fail "set failed"
wait_row "the right group has no glyph" "LEFT~< main"
join_is '<' 1 22 236 || fail "the join of the right group has not the colours (22 on 236)"
# Between two segments of the right group the glyph has the colour of the next one.
$TMUX set -g @bar "fill sessions windows" || fail "set failed"
wait_row "the right group has not two glyphs" "~< main < 0 nvim- < 1 zsh* <"
join_is '<' 1 22 236 || fail "the first join of two has not the colours (22 on 236)"
join_is '<' 2 24 22 || fail "the join between the segments has not the colours (24 on 22)"
join_is '<' 3 33 24 || fail "the join before the current tab (right group) has not the colours (33 on 24)"
join_is '<' 4 24 33 || fail "the join after the current tab (right group) has not the colours (24 on 33)"

# The centre: from the bar to the segment and back.
$TMUX set -g @bar "fill sessions fill" || fail "set failed"
wait_until "no joins in the centre" 'row 1 | grep -q "> main >"'
join_is '>' 1 236 22 || fail "the join of the centre start has not the colours (236 on 22)"
join_is '>' 2 22 236 || fail "the join of the centre end has not the colours (22 on 236)"

# The same background: no glyph. The panes have the colours of the windows.
$TMUX set -g @bar "windows panes" || fail "set failed"
$TMUX set -g @bar-panes-style bg=colour24,fg=colour15 || fail "set failed"
$TMUX set -g @bar-panes-current-style bg=colour24,fg=colour15 || fail "set failed"
$TMUX set -g @bar-windows-current-style bg=colour24,fg=colour15 || fail "set failed"
$TMUX set -g @bar-panes-current-format ' #P ' || fail "set failed"
wait_row "the tabs have a glyph between the same colours" " 0 nvim-  1 zsh*  0 >"
$TMUX set -gu @bar-panes-current-format || fail "set failed"
$TMUX set -gu @bar-panes-style || fail "set failed"
$TMUX set -gu @bar-panes-current-style || fail "set failed"
$TMUX set -g @bar-windows-current-style bg=colour33,fg=colour15 || fail "set failed"

# The glyph is drawn as it is written, outside and inside the loop of the tabs.
$TMUX set -g @bar "sessions windows" || fail "set failed"
for g in '#' '##' '%H' '%,}' '#[x]'; do
	$TMUX set -g @bar-separator-left "$g" || fail "set failed"
	wait_row "the glyph $g is not literal" " main $g 0 nvim- $g 1 zsh* $g$g"
done

# The default glyphs are the ones of Powerline (U+E0B0 and U+E0B2).
$TMUX set -gu @bar-separator-left || fail "set failed"
wait_until "the default glyph is not U+E0B0" 'row 1 | grep -q "$(printf "\356\202\260")"'
$TMUX set -g @bar "fill sessions" || fail "set failed"
$TMUX set -gu @bar-separator-right || fail "set failed"
wait_until "the default glyph is not U+E0B2" 'row 1 | grep -q "$(printf "\356\202\262")"'

cleanup
exit 0
