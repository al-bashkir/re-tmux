#!/bin/sh

# The commands that the parser builds: command aliases that have more than one
# command, an empty alias and an alias with a syntax error, the %if forms that
# are in the middle of a line (with %elif and %else, after ; and in { }), the
# formats of %if that need the client or the target, { } blocks, empty
# commands, and the lines that source-file -v and the error texts show.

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
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

$TMUX new-session -d -x 80 -y 24 -s t sleep 100 || fail "new-session failed"
$TMUX new-window -d -t t: sleep 100 || fail "new-window failed"
$TMUX set -s command-alias[100] 'two=display-message -p one ; display-message -p' ||
	fail "set command-alias failed"
$TMUX set -s command-alias[101] 'nop=' || fail "set command-alias failed"
$TMUX set -s command-alias[102] 'bad={' || fail "set command-alias failed"
$TMUX set -s command-alias[103] 'ml=display-message -p
display-message -p' || fail "set command-alias failed"
$TMUX set -s command-alias[104] 'nest=two' || fail "set command-alias failed"

# out TEXT WANT: the output of source-file (the standard error too) for a file
# with the text, with F for the name of the file. Option -v is in $V.
V=
out()
{
	printf '%s\n' "$1" >"$OUT/c.conf"
	res=$($TMUX source-file $V "$OUT/c.conf" 2>&1)
	res=$(printf '%s' "$res" | sed "s#$OUT/c.conf#F#")
	[ "$res" = "$2" ] || fail "'$1': got '$res', want '$2'"
}

# check WANT ARGS: the output of tmux with the arguments.
check()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1)
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}

# An alias with two commands: the arguments go to the last one.
out 'two x' 'one
x'
out 'two x
display -p y' 'one
x
y'
# An empty alias is an empty list; the arguments of it are dropped.
out 'nop' ''
out 'nop x' ''
out 'display -p a
nop
display -p b' 'a
b'
# An alias with an error: the error has the line of the file.
out 'bad' 'F:1: syntax error'
out 'display -p a
bad
display -p b
display -p c
bogus' 'F:2: syntax error'
# An alias of more than one line.
out 'ml x
bogus' 'F:2: unknown command: bogus'
# An alias is not expanded in the result of an alias.
out 'nest x' 'F:1: unknown command: two'
# %if in the middle of a line.
out '%if 1 display -p a %endif' 'a'
out '%if 0 display -p a %else display -p b %endif' 'b'
out '%if 0 display -p a %elif 1 display -p b %else display -p c %endif' 'b'
out '%if 0 display -p a %elif 0 display -p b %endif' ''
out '%if 0 display -p a %elif 0 display -p b %elif 1 display -p c %endif' 'c'
out 'display -p x ; %if 1 display -p a ; display -p a2 %endif ; display -p y' 'x
a
a2
y'
out 'display -p x ; %if 0 display -p a %else display -p b %endif' 'x
b'
out 'display -p x ; %if 1 display -p a %else display -p b %endif ; display -p z' 'x
a
z'
out '%if 1
%if 1 display -p inline %endif
%endif' 'inline'
# %if in { }.
out 'if -F 1 {
%if 0
display -p no
%else
display -p yes
%endif
}' 'yes'
out 'if -F 1 { %if 0 display -p no %else display -p yes %endif }' 'yes'
out 'if -F 1 { display -p a ; %if 1 display -p b %endif }' 'a
b'
# %if, %elif and %else in a row, with the blocks that are not taken.
out '%if 0
%if 0
x
%elif 1
y
%else
z
%endif
%elif 1
display -p outer-elif
%endif' 'outer-elif'
out '%if 1
display -p a
%elif 1
display -p b
%elif 0
display -p c
%else
display -p d
%endif' 'a'
out '%if 0
a
%elif 0
b
%elif 1
display -p c
%else
d
%endif' 'c'
out '%if 0
a
%elif 0
b
%else
display -p d
%endif' 'd'
out '%if 0
%elif 0
%elif 0
%else
display -p lastelse
%endif' 'F:2: syntax error'
# The format of %if sees the session of the client, and the target of a command
# that runs a string.
out '%if "#{==:#{session_name},t}"
display -p sess
%endif' 'sess'
check 'w1' if-shell -F -t t:1 1 \
	'%if "#{==:#{window_index},1}" display -p w1 %else display -p wo %endif'
check 'wo' if-shell -F -t t:0 1 \
	'%if "#{==:#{window_index},1}" display -p w1 %else display -p wo %endif'
check 'w1' run-shell -C -t t:1 \
	'%if "#{==:#{window_index},1}" display -p w1 %else display -p wo %endif'
# Empty commands.
out 'display -p a ; ; display -p b' 'a
b'
out ';' 'F:1: syntax error'
out ';;' 'F:1: syntax error'
out 'display -p a ;' 'a'
out '%hidden X=1 display' 'F:1: syntax error'
out 'X=1 Y=2 display -p a' 'F:1: syntax error'
# { } blocks.
out 'if -F 1 {
display -p a ;
display -p b ; display -p c
} {
display -p d
}' 'a
b
c'
out 'display -p {a}' 'F:1: command display-message: argument 1 must be "string"'
out 'if -F 0 { bad } { display -p ok }' 'F:1: syntax error'
out 'if -F 1 { } { display -p ok }' ''
out 'run-shell -C { display -p inbrace }' 'inbrace'
out 'if -F 1 { if -F 1 { display -p deep } }' 'deep'
out 'if -F 1 {
  display -p l1

  display -p l3 ; display -p l3b
}' 'l1
l3
l3b'
out 'display -p a
if -F 1 {
  bogus
}' 'F:3: unknown command: bogus'
# Strings that run: errors have no file name, and %if shows no line.
check 'unknown command: bogus' if-shell -F 1 'bogus'
check 'unknown command: bogus' if-shell -F 1 'display -p a ; bogus'
check 'unknown command: bogus' if-shell -F 1 'display -p a
bogus'
check 'syntax error' if-shell -F 1 'display -p a
%if 1
bogus'
check 'syntax error' if-shell -F 1 '%if 1
%endif
%endif'
# The commands that source-file -v shows.
V=-v
out 'display -p a ; display -p b
display -p c' 'F:1: display-message -p a ; display-message -p b
F:2: display-message -p c
a
b
c'
out 'if -F 1 { display -p in ; display -p in2 }
display -p out' 'F:1: display-message -p in ; display-message -p in2
F:1: if-shell -F 1 { display-message -p in ; display-message -p in2 }
F:2: display-message -p out
in
in2
out'
out 'two x
display -p y' 'F:1: display-message -p one ; display-message -p x
F:1: display-message -p one ; display-message -p x
F:2: display-message -p y
one
x
y'
out '%if 1
display -p y
%endif' 'F:2: display-message -p y
y'
out 'if -F 1 "display -p str"' 'F:1: if-shell -F 1 "display -p str"
str'
out 'if -F 1 { if -F 1 { display -p deep } }' 'F:1: display-message -p deep
F:1: if-shell -F 1 { display-message -p deep }
F:1: if-shell -F 1 { if-shell -F 1 { display-message -p deep } }
deep'
out 'display -p a ; bogus' 'F:1: unknown command: bogus'

exit 0
