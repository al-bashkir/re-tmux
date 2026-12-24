#!/bin/sh

# A line drawn again from the grid looks as it did when it was written: runs of
# ASCII of one style, runs of blanks, and cells that end a run (another colour,
# underscore colour, hyperlink, a space with an attribute, wide characters).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -LtestI$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestO$$ -f/dev/null"

DIR=$(mktemp -d) || exit 1

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
	rm -f "$DIR/app" "$DIR/first" "$DIR/again"
	rmdir "$DIR"
}
trap cleanup 0 1 15

cat >"$DIR/app" <<'EOF'
printf 'plain text    with spaces\033[K\n'
printf '\033[31mred run\033[32mgreen run\033[0m end\n'
printf '\033[38;5;200;48;5;17m256 run  256\033[0m\n'
printf '\033[38;2;1;2;3mrgb run  rgb\033[48;2;9;9;9m    \033[0m    x\n'
printf '\033[4munder  lined\033[0m  \033[7mre  verse\033[0m\n'
printf '\033[4;58;5;1maa\033[58;5;2mbb\033[0m\n'
printf '\033]8;;u\033\\li  nk\033]8;;\033\\    after\n'
printf 'ab\303\251cd\344\270\255ef\tgh\n'
printf '\033[44m\033[K\033[0mA\033[20G\033[41m   \033[0m    B\n'
printf '\033[38;2;1;2;3mA\033[48;2;4;5;6m          \033[0m|\n'
printf '\033(0lqqqk\033(B done\n'
printf '\033]2;done\a'
exec sleep 100
EOF

$INNER new-session -d -s inner -x40 -y12 "sh $DIR/app" || exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -s terminal-features 'xterm*:usstyle:hyperlinks:RGB' || exit 1

$OUTER new-session -d -s outer -x40 -y12 \
	"env TERM=xterm-256color $INNER -u attach-session -t inner" || exit 1
$OUTER set-option -g status off || exit 1
i=0
while [ "$($INNER display-message -p -t inner '#{pane_title}')" != done ]; do
	i=$((i + 1))
	[ $i -le 100 ] || exit 1
	sleep 0.1
done
sleep 1
$OUTER capture-pane -p -e -t outer >"$DIR/first" || exit 1

$INNER refresh-client -t "$($INNER list-clients -F '#{client_name}')" || exit 1
sleep 1
$OUTER capture-pane -p -e -t outer >"$DIR/again" || exit 1

grep -q 'plain text' "$DIR/first" || exit 1
diff "$DIR/first" "$DIR/again" >&2 || exit 1
exit 0
