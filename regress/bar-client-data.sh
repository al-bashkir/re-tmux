#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# The data segments of the bar that belong to one client, worked out when its bar is drawn: cwd is
# the current path of the active pane (`~` for HOME and under it, the plain path elsewhere),
# attached-clients is the number of clients of the session, synchronize-panes is the label and
# on or off for the window, ssh-session is user@host of the ssh command that the active pane runs
# (the user of ~/.ssh/config when the command has none; the port with @bar-ssh-session-show-port),
# or user@hostname of this machine, and continuum is the text of the Dracula segment from
# @continuum-save-interval and @continuum-save-last-timestamp (else the file `last` of
# tmux-resurrect). A label is drawn as it is written. An empty text draws no block.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
TMUX3="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest3"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
cleanup() {
	stop_server $TMUX3
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$D"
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

# The home of the server is a directory of this script (its real path, as the pane reports it), so
# `~` is known and nothing of the user is read. The sleep program has the name ssh in bin/.
mkdir -p "$D/home/sub" "$D/home/a#b,c" "$D/home/.ssh" "$D/bin" || exit 1
H=$(cd "$D/home" && pwd -P) || exit 1
tmp_real=$(cd /tmp && pwd -P) || exit 1
sleep_bin=$(command -v sleep) || exit 1
ln -s "$sleep_bin" "$D/bin/ssh" || exit 1
me=$(id -un)
host=$(uname -n)

stop_server $TMUX3
stop_server $TMUX2
stop_server $TMUX

env HOME="$H" XDG_DATA_HOME="$H/.local/share" $TMUX new -d -x80 -y24 -s main sh || fail "new failed"
$TMUX set -s escape-time 0 || fail "set failed"
$TMUX set -g status-interval 1 || fail "set failed"
# The colours are numbers from the 256 colours, so a check reads them as they are.
$TMUX set -g @bar-style bg=colour236,fg=colour253 || fail "set failed"
$TMUX set -g @bar-cwd-style bg=colour17,fg=colour231 || fail "set failed"
$TMUX set -g @bar-attached-clients-style bg=colour117,fg=colour18 || fail "set failed"
$TMUX set -g @bar-synchronize-panes-style bg=colour120,fg=colour22 || fail "set failed"
$TMUX set -g @bar-ssh-session-style bg=colour205,fg=colour16 || fail "set failed"
$TMUX set -g @bar-continuum-style bg=colour208,fg=colour17 || fail "set failed"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'

# cwd: the path of the pane after a cd (the pane runs sh, so the cd is the one of the script).
$TMUX set -g @bar cwd || fail "set failed"
$TMUX send-keys -t main 'cd /tmp' Enter || fail "send-keys failed"
wait_row "the path outside HOME is not plain" " $tmp_real"
colours_are "$tmp_real" 1 231 17 || fail "the path has not the colours (231 on 17)"
$TMUX send-keys -t main 'cd' Enter || fail "send-keys failed"
wait_row "HOME is not ~" " ~"
$TMUX send-keys -t main 'cd sub' Enter || fail "send-keys failed"
wait_row "a path under HOME is not ~/sub" " ~/sub"
# The path is drawn as it is.
$TMUX send-keys -t main 'cd; cd a#b,c' Enter || fail "send-keys failed"
wait_row "the path is not literal" " ~/a#b,c"
$TMUX set -g @bar-cwd-max-chars 3 || fail "set failed"
wait_row "max-chars did not cut the path" " …/…b,c"
$TMUX set -gu @bar-cwd-max-chars || fail "set failed"
$TMUX send-keys -t main 'cd /tmp' Enter || fail "send-keys failed"
wait_row "the path is not back" " $tmp_real"

# attached-clients: the clients of the session, singular and plural, nothing under the minimum.
$TMUX set -g @bar attached-clients || fail "set failed"
wait_row "one client is not shown" " 1 client"
colours_are '1 client' 1 18 117 || fail "the clients have not the colours (18 on 117)"
$TMUX3 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_row "two clients are not shown" " 2 clients"
$TMUX set -g @bar-attached-clients-plural 'c#,' || fail "set failed"
wait_row "the plural is not literal" " 2 c#,"
$TMUX set -gu @bar-attached-clients-plural || fail "set failed"
stop_server $TMUX3
wait_row "one client is not back" " 1 client"
$TMUX set -g @bar-attached-clients-singular 'x%y' || fail "set failed"
wait_row "the singular is not literal" " 1 x%y"
$TMUX set -gu @bar-attached-clients-singular || fail "set failed"
$TMUX set -g @bar-attached-clients-minimum 2 || fail "set failed"
wait_row "a number under the minimum is not nothing" ""
$TMUX set -gu @bar-attached-clients-minimum || fail "set failed"

# synchronize-panes: the label and on or off for the window; with auto-hide the label only when on.
$TMUX set -g @bar synchronize-panes || fail "set failed"
wait_row "the sync off is not shown" " Sync off"
colours_are 'Sync' 1 22 120 || fail "the sync has not the colours (22 on 120)"
$TMUX setw -t main synchronize-panes on || fail "setw failed"
wait_row "the sync on is not shown" " Sync on"
$TMUX set -g @bar-synchronize-panes-auto-hide true || fail "set failed"
wait_row "the label alone is not shown when on" " Sync"
$TMUX setw -t main synchronize-panes off || fail "setw failed"
wait_row "the sync off is not hidden" ""
$TMUX set -gu @bar-synchronize-panes-auto-hide || fail "set failed"
$TMUX set -g @bar-synchronize-panes-label 'S#,' || fail "set failed"
wait_row "the sync label is not literal" " S#, off"
$TMUX set -gu @bar-synchronize-panes-label || fail "set failed"

# ssh-session: not ssh, so user@hostname of this machine.
$TMUX set -g @bar ssh-session || fail "set failed"
wait_row "the user and the host are not shown" " $me@$host"
colours_are "$me@$host" 1 16 205 || fail "the session has not the colours (16 on 205)"
$TMUX set -g @bar-ssh-session-show-port true || fail "set failed"
wait_row "the port is shown for a pane that is not ssh" " $me@$host"
$TMUX set -gu @bar-ssh-session-show-port || fail "set failed"
$TMUX set -g @bar-ssh-session-only-when-connected true || fail "set failed"
wait_row "a pane that is not ssh is not nothing" ""
# A pane that runs ssh (a program with the name ssh; its first word is the host): the host, and the
# user of the config of ~/.ssh for it, else the user of this machine.
printf 'Host other\n  User nobody\nHost 1000\n  User cfguser\n' >"$H/.ssh/config" || exit 1
$TMUX new-window -t main "exec $D/bin/ssh 1000" || fail "new-window failed"
wait_row "the ssh host is not shown" " cfguser@1000"
$TMUX set -g @bar-ssh-session-show-port true || fail "set failed"
wait_row "the ssh port is not shown" " cfguser@1000:22"
$TMUX set -gu @bar-ssh-session-show-port || fail "set failed"
rm "$H/.ssh/config" || fail "rm failed"
wait_row "the user of this machine is not used" " $me@1000"
$TMUX kill-window -t main:1 || fail "kill-window failed"
wait_row "the ssh text is not gone with the pane" ""
$TMUX set -gu @bar-ssh-session-only-when-connected || fail "set failed"

# continuum: the countdown to the next save of tmux-continuum, from the time of the last save.
$TMUX set -g @bar continuum || fail "set failed"
$TMUX set -g @continuum-save-interval 15 || fail "set failed"
now=$(date +%s)
$TMUX set -g @continuum-save-last-timestamp $((now - 120)) || fail "set failed"
wait_row "the countdown is not T-13min" " T-13min"
colours_are 'T-13min' 1 17 208 || fail "the countdown has not the colours (17 on 208)"
$TMUX set -g @bar-continuum-mode time || fail "set failed"
wait_row "the time mode is not 2" " 2"
$TMUX set -g @bar-continuum-mode interval || fail "set failed"
wait_row "the interval mode is not 15" " 15"
$TMUX set -g @bar-continuum-mode alert || fail "set failed"
wait_row "the alert mode is not nothing" ""
$TMUX set -gu @bar-continuum-mode || fail "set failed"
wait_row "the countdown is not back" " T-13min"
$TMUX set -g @continuum-save-last-timestamp $(($(date +%s) + 600)) || fail "set failed"
wait_row "a last save in the future is not saved" " saved"
# An hour without a save: the date of the last one and the countdown, 45 minutes over.
$TMUX set -g @continuum-save-last-timestamp $(($(date +%s) - 3600)) || fail "set failed"
wait_until "the old save is not shown" 'row 1 | grep -Eq "^ last save: [0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}:[0-9]{2}; T\+45min$"'
$TMUX set -g @continuum-save-interval 0 || fail "set failed"
wait_row "the interval 0 is not off" " off"
$TMUX set -g @continuum-save-interval 15 || fail "set failed"
# No timestamp: the file `last` of tmux-resurrect, else no save.
$TMUX set -gu @continuum-save-last-timestamp || fail "set failed"
wait_row "no timestamp and no file is not no save" " no save"
mkdir -p "$H/.local/share/tmux/resurrect" || exit 1
touch "$H/.local/share/tmux/resurrect/last" || exit 1
wait_row "the file last is not a save" " saved"
$TMUX set -g @resurrect-dir '$HOME/nosuch' || fail "set failed"
wait_row "@resurrect-dir is not used" " no save"
mkdir -p "$H/nosuch" || exit 1
touch "$H/nosuch/last" || exit 1
wait_row "the file last of @resurrect-dir is not a save" " saved"

cleanup
exit 0
