#!/bin/sh
# Fails on tmux 3.8 on purpose: it accepts an escape that is not a character.

# The lexer of the command parser, for words in a file and in the arguments of
# tmux: the escapes (\a \b \e \f \n \r \s \t \v \\ \" \' \$, octal \NNN,
# \uXXXX and \UXXXXXXXX, and the bad ones), the quotes, ~ and ~user, $VAR and
# ${VAR}, comments, the end of a line and \ at the end of a line, { } across
# lines, the directives %if, %elif, %else, %endif and %hidden, NAME=value, the
# command aliases, and the error texts with the file name and the line.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
# ~ is the HOME of the server, and $FOO comes from its environment.
HOME=/home/lexer-test
FOO=fromenv
export HOME FOO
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
$TMUX set-environment -g GV gval || fail "set-environment failed"
$TMUX set-environment -g EMPTYV '' || fail "set-environment failed"

# conf TEXT: write the text to a file and source it. The result is the output
# of source-file (the standard error too) with the name of the file as F.
conf()
{
	printf '%s\n' "$1" >"$OUT/c.conf"
	res=$($TMUX source-file "$OUT/c.conf" 2>&1)
	res=$(printf '%s' "$res" | sed "s#$OUT/c.conf#F#")
}

# out TEXT WANT: the output of the commands in the text.
out()
{
	conf "$1"
	[ "$res" = "$2" ] || fail "'$1': got '$res', want '$2'"
}

# val ARG WANT: "set -g @x ARG" gives the value WANT (a format of printf) and
# no output; the value is compared as bytes.
val()
{
	conf "set -g @x ''
set -g @x $1"
	[ -z "$res" ] || fail "'$1': got '$res', want no output"
	got=$($TMUX show -gv @x | od -An -tx1)
	want=$(printf "$2\n" | od -An -tx1)
	[ "$got" = "$want" ] || fail "'$1': got '$got', want '$want'"
}

# err ARG WANT: "set -g @x ARG" gives the error WANT in line 2 of the file.
err()
{
	conf "set -g @x ''
set -g @x $1"
	[ "$res" = "F:2: $2" ] || fail "'$1': got '$res', want 'F:2: $2'"
}

# Escapes in double quotes.
val '"\a"' '\a'
val '"\b"' '\b'
val '"\e"' '\033'
val '"\f"' '\f'
val '"\n"' '\n'
val '"\r"' '\r'
val '"\s"' ' '
val '"\t"' '\t'
val '"\v"' '\v'
val '"\\"' '\\'
val '"\""' '"'
val '"\'"'"'"' "'"
val '"\$"' '$'
val '"\101"' 'A'
val '"\1011"' 'A1'
val '"\101\102"' 'AB'
val '"\8"' '8'
val '"\x"' 'x'
val '"\q"' 'q'
val '"\377"' '\377'
val '"\001"' '\001'
val '"A"' 'A'
val '"é"' '\303\251'
val '"AB"' 'AB'
val '"\U00000041"' 'A'
val '"\U0001F600"' '\360\237\230\200'
val '"é"' '\303\251'
# The same escapes outside quotes.
val '\a' '\a'
val '\n' '\n'
val '\s' ' '
val '\101' 'A'
val 'A' 'A'
val 'a\ b' 'a b'
val '\;' ';'
val '\~' '~'
val '\$FOO' '$FOO'
# Single quotes have no escapes.
val "'\\n'" '\\n'
val "'\\\\'" '\\\\'
val "'\$FOO'" '$FOO'
val "'~'" '~'
# Quotes in quotes, and words that are joined.
val "'a\"b'" 'a"b'
val "\"a'b\"" "a'b"
val "\"a\"'b'c" 'abc'
val '"a""b"' 'ab'
val "''\"\"" ''
# Bad escapes.
err '"\18"' 'invalid octal escape'
err '"\0"' 'invalid octal escape'
err '"\400"' 'invalid octal escape'
err '"\777"' 'invalid octal escape'
err '"a\0b"' 'invalid octal escape'
err '"\u"' 'invalid \u argument'
err '"\u41"' 'invalid \u argument'
err '"\uZZZZ"' 'invalid \u argument'
err '"\ud800"' 'invalid \u argument'
err '"\U0000004"' 'invalid \U argument'
err '"\Uffffffff"' 'invalid \U argument'
err '"\U0000d800"' 'invalid \U argument'
err '"\U00110000"' 'invalid \U argument'
err '"\u0000"' 'invalid \u argument'
# ~ and ~user.
root=$(getent passwd root | cut -d: -f6)
val '~' "$HOME"
val '~/a' "$HOME/a"
val '"~"' "$HOME"
val 'a~' 'a~'
val '~root' "$root"
val '~root/a' "$root/a"
err '~nosuchuser_x' 'syntax error'
err '~nosuchuser_x/a' 'syntax error'
# Variables of the environment of the server.
val '$FOO' 'fromenv'
val '${FOO}' 'fromenv'
val '$GV' 'gval'
val '${GV}' 'gval'
val '"$FOO"' 'fromenv'
val '"a $FOO b"' 'a fromenv b'
val '${FOO}bar' 'fromenvbar'
val '$FOO-bar' 'fromenv-bar'
val '${FOO}${GV}' 'fromenvgval'
val '$FOObar' ''
val '$NOPE_X' ''
val '${NOPE_X}' ''
val 'a${NOPE_X}b' 'ab'
val '$EMPTYV' ''
val '${}' ''
val '${1}' ''
val '$' '$'
val '$$' '$$'
val '$1' '$1'
val '"$"' '$'
val '"\$HOME"' '$HOME'
val '$HOME' "$HOME"
val '${HOME}/x' "$HOME/x"
err '${' 'invalid environment variable'
err '${FOO' 'invalid environment variable'
# Comments and the end of a command.
val 'a # comment' 'a'
val '"a # c"' 'a # c'
val 'a#b' 'a#b'
val '""#' '#'
val "'a';" 'a'
val 'a;set -g @x b' 'b'
out 'set -g @x #c' 'empty value'
out 'display -p a;
display -p b' 'a
b'
out 'display -p a ; display -p b' 'a
b'
out 'display -p a ;; display -p b' 'a
b'
out 'display -p a \; display -p b' 'F:1: command display-message: too many arguments (need at most 1)'
out '# comment
	# indented comment
display -p z' 'z'
out '

   display -p indented' 'indented'
# A line that ends with \ goes on with the next line, also in quotes.
out 'display -p a\
b' 'ab'
out 'display -p "a\
b"' 'ab'
out 'display -p a \
	b' 'F:2: command display-message: too many arguments (need at most 1)'
# A quote that is not closed goes to the end of the file, over lines.
out 'display -p a
display -p "b
c"
display -p d' 'a
b
c
d'
out 'display -p "unterminated' 'unterminated'
out "display -p 'unterminated" 'unterminated'
# { } across lines.
out 'if -F 1 {
  display -p in
  display -p in2
}' 'in
in2'
out 'if -F 1 { display -p in }
display -p out' 'in
out'
out 'if -F 1 { display -p in } {
  display -p else
}' 'in'
out 'if -F 0 { display -p in } {
  display -p else
}' 'else'
out 'if -F 1 {
}' ''
out 'if -F 1 {
  display -p "a } b"
}' 'a } b'
out 'if -F 1 {
  if -F 1 {
    display -p nested
  }
}' 'nested'
out 'if -F 1 {
  display -p one
  # comment }
  display -p two
}' 'one
two'
out 'if -F 1 { display -p one' 'F:2: syntax error'
out 'if -F 1 }' 'F:1: syntax error'
out 'bind-key z {
display -p "q
}' 'F:4: syntax error'
out 'display -p { a }' 'F:1: command display-message: argument 1 must be "string"'
# %if, %elif, %else and %endif, with formats and nested.
out '%if 1
display -p one
%endif' 'one'
out '%if 0
display -p one
%else
display -p two
%endif' 'two'
out '%if 0
display -p one
%elif 1
display -p two
%else
display -p three
%endif' 'two'
out '%if "#{==:a,a}"
display -p fmt
%endif' 'fmt'
out '%if "#{==:a,b}"
display -p fmt
%endif' ''
out '%if ""
display -p empty
%else
display -p emptyelse
%endif' 'emptyelse'
out '%if 1
%if 0
display -p inner0
%else
display -p inner1
%endif
display -p outer
%endif' 'inner1
outer'
out '%if 0
%if 1
display -p in1
%endif
%elif 1
display -p elif
%endif' 'elif'
out '%if 1
display -p a
%else
%if 1
display -p b
%endif
%endif' 'a'
# A command that is skipped is not parsed.
out '%if 0
bad command here
%endif
display -p after' 'after'
out '%if 1
display -p a
' 'F:4: syntax error'
out '%endif' 'F:1: syntax error'
out '%else' 'F:1: syntax error'
out '%elif 1' 'F:1: syntax error'
out '%if 1
%else
%else
%endif' 'F:2: syntax error'
out '%if 1
%else
%elif 1
%endif' 'F:2: syntax error'
out '%foo' 'F:1: syntax error'
out '%if' 'F:1: syntax error'
out '%if 1 2' 'F:1: syntax error'
out '%endif x' 'F:1: syntax error'
# NAME=value sets a variable of the environment of the server.
out 'FOO3=abc
display -p $FOO3' 'abc'
out 'FOO5="a b"
display -p "$FOO5"' 'a b'
out 'FOO6=
display -p "[$FOO6]"' '[]'
out '%hidden FOO9=hid
display -p $FOO9' 'hid'
out '%hidden FOO2=bar' ''
got=$($TMUX show-environment -g FOO2 2>&1)
[ -z "$got" ] || fail "hidden FOO2: '$got'"
got=$($TMUX show-environment -gh FOO2 2>&1)
[ "$got" = "FOO2=bar" ] || fail "hidden FOO2 with -h: '$got'"
got=$($TMUX show-environment -g FOO3 2>&1)
[ "$got" = "FOO3=abc" ] || fail "FOO3: '$got'"
out '%hidden' 'F:1: syntax error'
out '%hidden display -p x' 'F:1: syntax error'
out 'display -p a
bogus-cmd
display -p c' 'F:2: unknown command: bogus-cmd'
out 'display -p x extra extra' 'F:1: command display-message: too many arguments (need at most 1)'
out 'display -p "\u00"' 'F:1: invalid \u argument'
out 'display -p \u' 'F:1: syntax error'
out '=x' 'F:1: unknown command: =x'
out 'A-B=c' 'F:1: unknown command: A-B=c'
out 'FOO7 =c' 'F:1: unknown command: FOO7'
# Command aliases: in a file, in { }, in a chain, and in the arguments.
$TMUX set -s command-alias[100] 'foo=display-message -p' ||
	fail "set command-alias failed"
$TMUX set -s command-alias[101] 'bar=foo-x' || fail "set command-alias failed"
$TMUX set -s command-alias[102] 'ec=display-message -p "[a b]"' ||
	fail "set command-alias failed"
$TMUX set -s command-alias[103] 'loop=loop' || fail "set command-alias failed"
out 'foo hello' 'hello'
out 'bar hello' 'F:1: unknown command: foo-x'
out 'ec' '[a b]'
out 'ec extra' 'F:1: command display-message: too many arguments (need at most 1)'
out 'loop' 'F:1: unknown command: loop'
out 'fo hello' 'F:1: unknown command: fo'
out 'if -F 1 { foo hi }' 'hi'
# The arguments of tmux: words that end in \; are commands that are joined.
check()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1)
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}
check 'viaargv' foo viaargv
check '[a b]' ec
check 'a;
b' display-message -p 'a\;' \; display-message -p b
check 'a\;
b' display-message -p 'a\\;' \; display-message -p b
check 'a
b' display-message -p a \; display-message -p b
check 'a
b' display-message -p a \; \; display-message -p b
check 'a' display-message -p 'a;'
check 'unknown command: foo-x' display-message -p a \; foo-x

exit 0
