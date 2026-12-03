#!/bin/sh

# The O loop goes through options and the V loop through an environment, with
# the values option_name, option_value, option_is_array, option_array_index,
# option_array_first, option_array_last, option_array_count, option_is_hook,
# option_is_user, environ_name, environ_value, environ_hidden, environ_removed,
# loop_index and loop_last_flag. A value is not expanded or run, and it is
# kept as it is when it has quotes, #, braces, newlines or bytes that are not
# UTF-8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 0.3

TMP=$(mktemp -d) || exit 1
trap 'rm -rf "$TMP"; $TMUX kill-server 2>/dev/null' 0 1 15

fail() { echo "$1"; exit 1; }
# test_format format expected
test_format() {
	out=$($TMUX display-message -p -t s "$1")
	[ "$out" = "$2" ] || fail "'$1': expected '$2', got '$out'"
}
# Write the expansion of $1 in a file, with the text of the loops as it is.
expand() { rm -f "$TMP/out"; $TMUX run-shell -t s "printf %s $1 >'$TMP/out'" || fail "run-shell $1"; }

$TMUX new -d -s s -x80 -y24 'sleep 100' || exit 1
$TMUX set -g @a 1 || exit 1
$TMUX set -g @b 2 || exit 1
$TMUX set -t s @c 3 || exit 1
$TMUX set -w -t s @d 4 || exit 1
$TMUX set -p -t s @e 5 || exit 1
$TMUX set -gw @f 6 || exit 1
$TMUX set -s @g 7 || exit 1

# Only the options of the scope that is asked for: user options are shown
# as they are (@c is in the session, @a and @b are global).
USER='#{?#{m:@*,#{option_name}},#{option_name}=#{option_value} ,}'
test_format "#{O:$USER}" '@c=3 '
test_format "#{O/s:$USER}" '@c=3 '
test_format "#{O/g:$USER}" '@a=1 @b=2 '
test_format "#{O/sg:$USER}" '@a=1 @b=2 '
test_format "#{O/w:$USER}" '@d=4 '
test_format "#{O/gw:$USER}" '@f=6 '
test_format "#{O/p:$USER}" '@e=5 '
test_format "#{O/gp:$USER}" ''
test_format "#{O/v:$USER}" '@g=7 '
test_format "#{O/x:$USER}" ''
test_format "#{O/gx:$USER}" '@a=1 @b=2 '

# The values of one option.
test_format '#{O/g:#{?#{==:#{option_name},@a},#{option_is_array}#{option_array_index}#{option_array_first}#{option_array_last}#{option_array_count}#{option_is_hook}#{option_is_user},}}' '000001'
test_format '#{O/g:#{?#{==:#{option_name},status-left},#{option_is_array}[#{option_array_index}]#{option_array_first}#{option_array_last}#{option_array_count}#{option_is_hook}#{option_is_user},}}' '0[]00000'

# The last flag is set in the last option only.
test_format '#{O/g:#{?loop_last_flag,#{?#{>:#{loop_index},10},last,short},}}' 'last'
n=$($TMUX display-message -p -t s '#{O/g:x}' | wc -c)
[ "$n" -gt 50 ] || fail "global options: $n"

# Array options: one run for each item.
$TMUX set -g command-alias[100] 'aa=display-message a' || exit 1
$TMUX set -g command-alias[200] 'bb=display-message b' || exit 1
# (command-alias is a server option: the items are not first or last, and 200 is the last one.)
test_format '#{O/v:#{?#{==:#{option_name},command-alias},#{?#{m:aa=*,#{option_value}},#{option_array_index}:#{option_array_first}#{option_array_last}#{option_is_array}#{?#{>:#{option_array_count},2},many,few} ,},}}' '100:001many '
test_format '#{O/v:#{?#{==:#{option_name},command-alias},#{?#{m:bb=*,#{option_value}},#{option_array_index}:#{option_array_first}#{option_array_last}#{option_is_array}#{?#{>:#{option_array_count},2},many,few} ,},}}' '200:011many '
test_format '#{O/v:#{?#{==:#{option_name},command-alias},#{option_array_index} ,}}' "$($TMUX show -s command-alias | sed 's/^command-alias\[\([0-9]*\)\].*/\1 /' | tr -d '\n')"
# A hook.
$TMUX set-hook -g after-new-window 'display-message hook' || exit 1
test_format '#{O/g:#{?#{==:#{option_name},after-new-window},#{option_is_hook}#{option_is_array},}}' '11'

# Values that are not expanded, run or changed.
for v in "it's" '#{pane_id}' '#[bg=red]' '}{' '#{' '$(touch '"$TMP"'/ran)' '`touch '"$TMP"'/ran`' \
    "line1
line2" '#'; do
	$TMUX set -g @v "$v" || fail "set"
	expand "#{O/g:#{?#{==:#{option_name},@v},#{q|s:option_value},}}"
	[ "$(cat "$TMP/out"; echo x)" = "${v}x" ] || fail "option value '$v' changed: $(cat "$TMP/out")"
done
[ ! -e "$TMP/ran" ] || fail "a command in an option ran"

# An environment: the one of the session, the global one, and the one of the client.
$TMUX set-environment -g GE1 "g'e #{x}" || exit 1
$TMUX set-environment -g GE2 g2 || exit 1
$TMUX set-environment -t s SE1 "se1 #[x]" || exit 1
$TMUX set-environment -t s -h SE2 hidden || exit 1
$TMUX set-environment -t s -r SE3 || exit 1
ENV='#{?#{m:[GS]E?,#{environ_name}},#{environ_name}=#{environ_value}|#{environ_hidden}#{environ_removed} ,}'
test_format "#{V:$ENV}" 'SE1=se1 #[x]|00 SE2=hidden|10 SE3=|01 '
test_format "#{V/s:$ENV}" 'SE1=se1 #[x]|00 SE2=hidden|10 SE3=|01 '
test_format "#{V/g:$ENV}" "GE1=g'e #{x}|00 GE2=g2|00 "
test_format "#{V/x:$ENV}" ''
test_format "#{V/gs:$ENV}" ''

# The index is the number of the entry and the last flag is set in the last one.
n=$($TMUX display-message -p -t s '#{V/g:x}' | wc -c)
test_format '#{V/g:#{?loop_last_flag,#{loop_index},}}' "$((n - 2))"

# The environment of the client that runs the command.
out=$(CE=client-env-value $TMUX display-message -p -t s '#{V/c:#{?#{==:#{environ_name},CE},#{environ_value},}}')
[ "$out" = client-env-value ] || fail "client environment: '$out'"

# Values that are not expanded, run or changed.
for v in "it's" '#{pane_id}' '}{' '$(touch '"$TMP"'/ran)' "line1
line2"; do
	$TMUX set-environment -g EV "$v" || fail "set-environment"
	expand "#{V/g:#{?#{==:#{environ_name},EV},#{q|s:environ_value},}}"
	[ "$(cat "$TMP/out"; echo x)" = "${v}x" ] || fail "environment value '$v' changed: $(cat "$TMP/out")"
done
[ ! -e "$TMP/ran" ] || fail "a command in an environment value ran"

# Bytes that are not UTF-8 in a value do not stop the server.
$TMUX set-environment -g EB "$(printf 'a\377b')" || fail "set-environment bytes"
$TMUX set -g @ob "$(printf 'a\377b')" || fail "set bytes"
$TMUX display-message -p -t s '#{V/g:#{environ_name}=#{environ_value} }#{O/g:#{option_name}=#{option_value} }' >/dev/null ||
	fail "loops with bytes"
$TMUX run-shell -t s "printf %s #{V/g:#{q|s:environ_value}} #{O/g:#{q|s:option_value}} >/dev/null" || fail "run-shell bytes"

# A loop in a loop does not stop the server.
$TMUX display-message -p -t s '#{O/g:#{O/g:#{V/g:#{option_name}#{environ_name}}}}' >/dev/null 2>&1
$TMUX display-message -p ok >/dev/null || fail "server stopped"

exit 0
