#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no completion command.
#
# `retmux completion bash` and `retmux completion zsh` print a completion for retmux and tmux. A
# pane runs each shell with it, and the test types a line and Tab. Checks: commands (of tmux, of
# retmux only, and those that run in the client), an alias, flags, the values of -t from the live
# server, a second command after \;, a command in a command, the name tmux, that a completion
# starts no server on the socket of the line, that Tab does not run a program that the line names by
# its path, and that Tab quotes a session name and does not run a command in it.
# A shell that is not installed is skipped.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

cleanup() {
	stop_server $TMUX
	rm -f "$D/bin/retmux" "$D/bin/tmux" "$D/fpath/_retmux" "$D/retmux.bash" "$D/dump" \
		"$D/dir/tmux" "$D/ran" "$D/refuse"
	rmdir "$D/bin" "$D/fpath" "$D/dir" "$D"
}
fail() { echo "$shell: $1"; cleanup; exit 1; }

screen() { $TMUX capturep -p -t work; }
# wait_screen PATTERN MESSAGE: wait (at most about 5 s) until a line of the screen matches.
wait_screen() {
	n=0
	until screen | grep -q -- "$1"; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$2: $(screen | head -20)"
		sleep 0.05
	done
}
# tab LINE PATTERN: type LINE and Tab on an empty line; then a line of the screen matches PATTERN.
tab() {
	$TMUX send-keys -t work C-c
	$TMUX send-keys -t work C-l
	$TMUX send-keys -t work -l "$1"
	wait_screen "^> $(printf '%s' "$1" | sed 's/[\\*.[]/\\&/g; s/ *$//')\$" "the line is not typed"
	$TMUX send-keys -t work Tab
	wait_screen "$2" "'$1' Tab"
}
# start SHELL SETUP: a pane of the session work runs SHELL, which gets the line SETUP.
start() {
	$TMUX new -d -x200 -y40 -s work -n edit -c "$D" \
		"PATH=$D/bin:$PATH INPUTRC=/dev/null exec $1" || fail "new failed"
	$TMUX send-keys -t work "$2; PS1='> '; clear" Enter
	wait_screen '^>$' "the shell does not start"
}

# The lines that complete in the same way in each shell.
check_lines() {
	tab 'retmux kill-ses' '^> retmux kill-session$'
	# The server that gives the usage texts refuses a client while it exits.
	: >"$D/refuse"
	tab 'retmux next-ag' '^> retmux next-agent$'
	[ -e "$D/refuse" ] && fail "the completion did not ask for the commands"
	tab 'retmux restore-s' '^> retmux restore-save$'
	tab 'retmux completion ba' '^> retmux completion bash$'
	tab 'tmux rename-w' '^> tmux rename-window$'
	tab 'retmux showm' '^> retmux showmsgs$'
	tab 'retmux splitw -c /et' '^> retmux splitw -c /etc/$'
	tab 'retmux neww readl' '^> retmux neww readlink$'
	tab 'retmux kill-session -t oth' '^> retmux kill-session -t other$'
	tab 'retmux kill-session -toth' '^> retmux kill-session -tother$'
	tab 'retmux kill-session -t "oth' '^> retmux kill-session -t "other"$'
	tab 'retmux kill-session -t "two' '^> retmux kill-session -t "two words"$'
	tab 'retmux kill-session -t two' '^> retmux kill-session -t two\\ words$'
	tab 'retmux killw -t other:' '^> retmux killw -t other:0$'
	tab 'retmux new -d \; kill-serv' '^> retmux new -d \\; kill-server$'
	tab 'retmux bind -n x kill-ses' '^> retmux bind -n x kill-session$'
	tab 'retmux set -g history-l' '^> retmux set -g history-limit$'
	tab 'retmux set -g @my-o' '^> retmux set -g @my-option$'
	tab 'retmux select-layout even-h' '^> retmux select-layout even-horizontal$'
	tab 'retmux ls > /et' '^> retmux ls > /etc/$'
	tab 'retmux next-agent -' '^-a  *-c'
	# The usage has [user|group]: zsh evaluates the action, so the kind must be quoted.
	# There is nothing to complete: the X is typed after the completion has ended.
	tab 'retmux server-access ' 'server-access$'
	$TMUX send-keys -t work -l X
	wait_screen 'server-access X$' "the completion of user|group"
	screen | grep -q 'error\|not found' && fail "an error in the completion: $(screen | head -5)"
	# Tab must not run a program that is only named by its path.
	tab "$D/dir/tmux kill-ses" 'tmux kill-session$'
	[ -e "$D/ran" ] && fail "Tab ran the program of the path"
	# The name of a session is data: Tab must not run it, and Enter must not run it either.
	tab 'retmux has -t mine' '^> retmux has -t mine\\ \\$\\(touch\\ ran\\)$'
	$TMUX send-keys -t work '; echo status=$?' Enter
	wait_screen '^status=0$' "the completed name is not the name of the session"
	[ -e "$D/ran" ] && fail "the completion ran a command in a session name"
	# A server that does not run has nothing to complete.
	tab 'retmux -L nosuch kill-session -t wor' 'kill-session -t wor$'
	$TMUX send-keys -t work -l X
	wait_screen 'kill-session -t worX$' "the completion for a server that does not run"
}

shell=completion
mkdir "$D/bin" "$D/fpath" "$D/dir" || exit 1
printf '#!/bin/sh\n: >"%s/ran"\nexec "%s" "$@"\n' "$D" "$TEST_TMUX" >"$D/dir/tmux"
chmod 755 "$D/dir/tmux" || fail "chmod failed"
ln -s "$TEST_TMUX" "$D/bin/tmux" || fail "ln failed"
# This retmux fails one list-commands if the file "refuse" exists.
cat >"$D/bin/retmux" <<EOF
#!/bin/sh
case "\$*" in *list-commands*) rm "$D/refuse" 2>/dev/null && exit 1 ;; esac
exec "$TEST_TMUX" "\$@"
EOF
chmod 755 "$D/bin/retmux" || fail "chmod failed"

$TEST_TMUX completion zsh >"$D/fpath/_retmux" 2>/dev/null || fail "completion zsh failed"
[ "$(head -1 "$D/fpath/_retmux")" = "#compdef retmux tmux" ] || fail "not a zsh completion"
$TEST_TMUX completion bash >"$D/retmux.bash" 2>/dev/null || fail "completion bash failed"
$TEST_TMUX completion nosuchshell >/dev/null 2>&1 && fail "completion nosuchshell did not fail"

stop_server $TMUX
$TMUX new -d -s other -n logs 'sleep 600' || fail "new other failed"
$TMUX new -d -s 'two words' 'sleep 600' || fail "new two words failed"
$TMUX new -d -s 'mine $(touch ran)' 'sleep 600' || fail "new mine failed"
$TMUX set -g @my-option 1 || fail "set failed"

shell=bash
if command -v bash >/dev/null; then
	# The way of the README to load it.
	got=$(PATH="$D/bin:$PATH" bash --norc -c 'eval "$(retmux completion bash)"
		complete -p retmux tmux' | grep -c -- '-F _retmux')
	[ "$got" = 2 ] || fail "eval did not register the completion: $got"
	start 'bash --norc --noprofile' ". $D/retmux.bash; bind 'set show-all-if-ambiguous on'"
	check_lines
	$TMUX kill-session -t work || fail "kill-session failed"
fi

shell=zsh
if command -v zsh >/dev/null; then
	# The second way to load it: source, with no file in fpath.
	got=$(PATH="$D/bin:$PATH" zsh -f -c 'autoload -Uz compinit; compinit -D -u
		source <(retmux completion zsh); print $_comps[retmux] $_comps[tmux]')
	[ "$got" = "_retmux _retmux" ] || fail "source did not register the completion: $got"
	start 'zsh -f' "fpath=($D/fpath \$fpath); autoload -Uz compinit; compinit -u -d $D/dump"
	check_lines
fi

sock=$($TMUX display -p '#{socket_path}')
[ -e "${sock%/*}/nosuch" ] && fail "the completion started a server"

cleanup
exit 0
