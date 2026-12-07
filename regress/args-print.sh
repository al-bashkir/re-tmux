#!/bin/sh

# A command is printed from its arguments (list-keys, the format key_command,
# show-hooks and the hook formats hook_arguments, hook_argument_N, hook_flag_X
# and hook_flag_X_N): the flags without a value first, then the flags with
# values in the order of the flag characters (a flag that is given again keeps
# all its values), then the arguments; an argument is quoted and escaped, and
# the commands in { } are printed again.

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

$TMUX new-session -d -x 80 -y 24 -s t sleep 100 || fail "new-session failed"

# check WANT ARGS...: bind the command and print it again.
check()
{
	want=$1
	shift
	$TMUX bind-key -T t a "$@" || fail "bind-key $*: failed"
	got=$($TMUX list-keys -T t -F '#{key_command}' a)
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
	$TMUX unbind-key -T t a
}

# Quotes and escapes in an argument.
check 'send-keys "a b" \~x "it'"'"'s" "say \"hi\"" '"''"' "#{x}" "a\$b" \% "{x}" \~ a\\b' \
	send-keys 'a b' '~x' "it's" 'say "hi"' '' '#{x}' 'a$b' '%' '{x}' '~' 'a\b'
check 'send-keys \# * ? [ \$ "a$" "\${x}" "a}b" \{ \} "a#b" "#a" "a%b" "a'"'"'b" '"'a\"b'"' "a\"b c" "a'"'"'b c" "a b\"" "a'"'"'b "' \
	send-keys '#' '*' '?' '[' '$' 'a$' '${x}' 'a}b' '{' '}' 'a#b' '#a' 'a%b' "a'b" 'a"b' 'a"b c' "a'b c" 'a b"' "a'b "
check 'send-keys "a;b"' send-keys 'a;b'
check 'send-keys \"' send-keys '"'
check "send-keys \\'" send-keys "'"
check 'send-keys \\' send-keys '\'
check 'send-keys " "' send-keys ' '
check 'send-keys "  "' send-keys '  '
check 'send-keys " ~"' send-keys ' ~'
check 'send-keys a~' send-keys 'a~'
check 'send-keys \~a' send-keys '~a'
check 'send-keys \~~' send-keys '~~'
check "send-keys ''" send-keys ''
check 'send-keys a\nb' send-keys 'a
b'
check 'send-keys a\tb\001c\033d' send-keys "$(printf 'a\tb\001c\033d')"
check 'send-keys \377' send-keys "$(printf '\377')"
check 'send-keys '"'"'é"'"'"'' send-keys 'é"'
check 'send-keys é😀' send-keys 'é😀'

# Flags: without a value first, with values in the order of the characters.
check 'send-keys -X -N 3 cursor-up' send-keys -N 3 -X cursor-up
check 'send-keys -x --' send-keys -- -x --
check 'send-keys -l -x' send-keys -l -- -x
check 'display-message -p -F "#{x}" -x' display-message -pF '#{x}' -- -x
check 'display-message -p -c x -t =: y' display-message -t '=:' -c x -p y
check 'send-keys -N 2 -N 3 -N 4 -t :.0 -t :.0 x' send-keys -t :.0 -t :.0 -N 2 -N 3 -N 4 x
check 'new-window -d -c /tmp -e A=1 -e "B=a b" -n w sleep 100' \
	new-window -d -e A=1 -e 'B=a b' -n w -c /tmp sleep 100
check 'copy-mode -eq' copy-mode -e -q
check 'resize-pane -D 3 -t :.1 -x "50%"' resize-pane -t :.1 -x 50% -D 3
check 'run-shell -b -d 1 "a \"b\" c"' run-shell -b -d 1 'a "b" c'
check 'command-prompt -T command -p x: "set -g @r \"%%\""' \
	command-prompt -T command -p 'x:' 'set -g @r "%%"'

# Commands in { } are printed again (the commands are not the strings).
cat >"$OUT/c.conf" <<'EOF'
bind-key -T t a if-shell -F '#{==:1,1}' { display -p yes } { display -p no }
bind-key -T t b if-shell -F 1 { display -p "a b" ; display -p 'c' } 'display -p x'
bind-key -T t c confirm-before -p 'ok?' -y { display -p c }
bind-key -T t d display-menu -T t -x 5 -y 5 name n { display -p 1 } name2 m 'display -p 2'
bind-key -T t e run-shell -C { display -p 1 ; display -p 2 }
bind-key -T t f { display -p x ; display -p y }
bind-key -T t g if-shell -F 1 { if-shell -F 1 { display -p "q r" } }
bind-key -T t h command-prompt { display -p z }
bind-key -T t j if-shell -F 1 { display -p '' ; display -p "{x}" }
EOF
$TMUX source-file "$OUT/c.conf" || fail "source-file failed"
# printed WANT KEY: the command of the binding.
printed()
{
	got=$($TMUX list-keys -T t -F '#{key_command}' "$2")
	[ "$got" = "$1" ] || fail "binding $2: got '$got', want '$1'"
}
printed 'if-shell -F "#{==:1,1}" { display-message -p yes } { display-message -p no }' a
printed 'if-shell -F 1 { display-message -p "a b" ; display-message -p c } "display -p x"' b
printed 'confirm-before -y -p ok? { display-message -p c }' c
printed 'display-menu -T t -x 5 -y 5 name n { display-message -p 1 } name2 m "display -p 2"' d
printed 'run-shell -C { display-message -p 1 ; display-message -p 2 }' e
printed 'display-message -p x \; display-message -p y' f
printed 'if-shell -F 1 { if-shell -F 1 { display-message -p "q r" } }' g
printed 'command-prompt { display-message -p z }' h
printed "if-shell -F 1 { display-message -p '' ; display-message -p \"{x}\" }" j

# The hook formats have the same arguments.
# hook WANT: the value of the option @h after the last command.
hook()
{
	got=$($TMUX show-options -gv @h)
	[ "$got" = "$1" ] || fail "hook: got '$got', want '$1'"
}
$TMUX set-hook -g after-send-keys 'set -gF @h "#{hook_arguments}|#{hook_flag_N}|#{hook_flag_N_0}|#{hook_flag_l}|#{hook_flag_t}|#{hook_flag_t_0}|#{hook_flag_t_1}|#{hook_argument_0}|#{hook_argument_1}|#{hook_argument_2}|#{hook_argument_3}"' ||
	fail "set-hook failed"
$TMUX send-keys -l -t :.0 a 'b c' '~x' ''
hook '-l -t :.0 a "b c" \~x '"''"'|||1|:.0|:.0||a|b c|~x|'
$TMUX send-keys -t :.0 -t :.0 -N 2 -N 3 -N 4 x
hook '-N 2 -N 3 -N 4 -t :.0 -t :.0 x|4|2||:.0|:.0|:.0|x|||'
$TMUX set-hook -g after-new-window 'set -gF @h "#{hook_arguments}|#{hook_flag_e}|#{hook_flag_e_0}|#{hook_flag_e_1}|#{hook_flag_e_2}|#{hook_flag_n}|#{hook_flag_d}|#{hook_flag_P}|#{hook_flag_F}|#{hook_argument_0}|#{hook_argument_1}"' ||
	fail "set-hook failed"
$TMUX new-window -d -e A=1 -e 'B=a b' -e C -n 'x y' -PF '#{window_index}' sleep 100 'a "b"' >/dev/null
hook '-Pd -F "#{window_index}" -e A=1 -e "B=a b" -e C -n "x y" sleep 100 "a \"b\""|C|A=1|B=a b|C|x y|1|1|#{window_index}|sleep|100'
$TMUX set-hook -g after-display-message 'set -gF @h "#{hook_arguments}|#{hook_flag_p}|#{hook_flag_F}|#{hook_argument_0}"' ||
	fail "set-hook failed"
$TMUX display-message -p -- -x >/dev/null
hook '-p -x|1||-x'
$TMUX display-message -pF '#{x}' >/dev/null
hook '-p -F "#{x}"|1|#{x}|'

exit 0
