#!/bin/sh
# Fails on tmux 3.8 on purpose: it has no prompt-completion-format option.

# Check the display and selection of inline command completions.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export TERM LC_ALL
. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"
# A short name, so that the line with it fits the client.
MARK=/tmp/pc$$
rm -f "$MARK"
trap '$TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; rm -f "$MARK"' EXIT

$TMUX new-session -d || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g message-style 'fg=white,bg=black,fill=black' || exit 1
$TMUX2 new-session -d -x 80 -y 24 "$TMUX attach" || exit 1
$TMUX2 set -g status off || exit 1
wait_for_clients 1 $TMUX || exit 1

# Open the prompt with a word ready for completion.
open_prompt()
{
	$TMUX command-prompt -b -p cmd -I "$1" 'set -g @result "%%"'
}

# Click a terminal column on the prompt row.
click_column()
{
	seq=$(printf '\033[<0;%s;24M\033[<0;%s;24m' "$1" "$1")
	$TMUX2 send-keys -l "$seq"
}

prompt_line() { $TMUX2 capture-pane -p -S 23 -E 23; }

# Tab on the common prefix shows the matches.
open_prompt move- || exit 1
$TMUX2 send-keys Tab || exit 1
wait_for_text 'cmd move- move-pane move-window' prompt_line || exit 1

# Check the prefix, suffix and following separator on the rendered line.
cells=$($TMUX2 capture-pane -pR) || exit 1
for expected in '10 .*attr=DIM\[' '15 .*attr=BRIGHT,UNDERSCORE\[' \
    '19 .*attr=NONE\['; do
	printf '%s\n' "$cells" | grep -q "C 23,${expected}" || exit 1
done
$TMUX2 send-keys Enter || exit 1
wait_for_output 'move-' $TMUX show -gv @result || exit 1

# A label that is cut at the right edge is still a match to click.
$TMUX2 resize-window -x 25 || exit 1
open_prompt move- || exit 1
$TMUX2 send-keys Tab || exit 1
wait_for_output 'cmd move- move-pane move-' prompt_line || exit 1
click_column 22 || exit 1
$TMUX2 send-keys Enter || exit 1
wait_for_output 'move-window ' $TMUX show -gv @result || exit 1
$TMUX2 resize-window -x 80 || exit 1

# Shorten the labels and click the first cell of the second suffix.
$TMUX set -g prompt-completion-format '#[bold]#{completion_suffix}' || exit 1
open_prompt move- || exit 1
$TMUX2 send-keys Tab || exit 1
wait_for_text 'cmd move- pane window' prompt_line || exit 1
click_column 16 || exit 1
wait_for_text 'cmd move-window' prompt_line || exit 1
$TMUX2 send-keys Enter || exit 1
wait_for_output 'move-window ' $TMUX show -gv @result || exit 1

# Show two wide suffixes after a wide prefix.
$TMUX set -s 'command-alias[102]' 'wide-選字=list-keys' || exit 1
$TMUX set -s 'command-alias[103]' 'wide-選詞=list-keys' || exit 1
open_prompt wide-選 || exit 1
$TMUX2 send-keys Tab || exit 1
wait_for_text 'cmd wide-選 字 詞' prompt_line || exit 1

# With only one column left for 詞, clicking the blank cell selects nothing.
$TMUX2 resize-window -x 16 || exit 1
wait_for_output 'cmd wide-選 字' prompt_line || exit 1
click_column 16 || exit 1
$TMUX2 send-keys Enter || exit 1
wait_for_output 'wide-選' $TMUX show -gv @result || exit 1

$TMUX2 resize-window -x 80 || exit 1
open_prompt wide-選 || exit 1
$TMUX2 send-keys Tab || exit 1
wait_for_text 'cmd wide-選 字 詞' prompt_line || exit 1

# Either cell of the suffix belongs to its match. Click the second cell.
click_column 17 || exit 1
$TMUX2 send-keys Enter || exit 1
wait_for_output 'wide-選詞 ' $TMUX show -gv @result || exit 1

# A name is text in the default format: it is no style and no command.
$TMUX set -gu prompt-completion-format || exit 1
$TMUX set -s 'command-alias[104]' "zz#[bg=red]a=list-keys" || exit 1
$TMUX set -s 'command-alias[105]' "zz#(touch $MARK)=list-keys" || exit 1
# The input is a format: ## is one #.
open_prompt 'zz##' || exit 1
$TMUX2 send-keys Tab || exit 1
wait_for_text "cmd zz# zz#(touch $MARK" prompt_line || exit 1
wait_for_text 'zz#[bg' prompt_line || exit 1
$TMUX2 send-keys C-c || exit 1
[ ! -e "$MARK" ] || exit 1

# With the cursor before the end there is no list.
open_prompt 'move- x' || exit 1
$TMUX2 send-keys Home Right Right Tab || exit 1
wait_for_text 'cmd move- x' prompt_line || exit 1
prompt_line | grep -q move-pane && exit 1
$TMUX2 send-keys C-c || exit 1

exit 0
