#!/bin/sh

# set-environment and show-environment: a variable of a session or, with -g,
# of the global environment; -F expands a format in the value; -h hides the
# variable (show-environment -h shows it); -r marks it as removed (shown as
# -NAME, and as unset NAME; with -s); -u deletes it; show-environment -s
# gives shell commands. An empty name, a name with =, a missing value and a
# value with -r or -u are errors.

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

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# show ARGS...: the output of show-environment (it must work).
show()
{
	out=$($TMUX show-environment "$@" 2>&1) || fail "show-environment $* failed: $out"
	echo "$out"
}

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# set ARGS...: set-environment (it must work).
set_()
{
	$TMUX set-environment "$@" || fail "set-environment $* failed"
}

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s2 -x 80 -y 24 sleep 100 || fail "new-session failed"

# A variable of a session, and of the global environment.
set_ -g G1 g1
set_ -t s1 A one
set_ -t s1 B 'two words'
set_ -t s2 A other
want "-g" "$(show -g G1)" G1=g1
want "session" "$(show -t s1 A)" A=one
want "value" "$(show -t s1 B)" "B=two words"
want "other session" "$(show -t s2 A)" A=other
want "global is not in the session" "$(err show-environment -t s1 G1)" "unknown variable: G1"
want "unknown" "$(err show-environment -t s1 NOPE)" "unknown variable: NOPE"
want "unknown global" "$(err show-environment -g NOPE)" "unknown variable: NOPE"
set_ -g -t s1 G2 v
want "-g and -t" "$(show -g G2)" G2=v
want "-g and -t, session" "$(err show-environment -t s1 G2)" "unknown variable: G2"
want "list" "$(show -t s1 | grep -E '^(A|B)=' | tr '\n' ' ')" "A=one B=two words "

# -s: shell commands, with the value in double quotes.
want "-s" "$(show -s -t s1 A)" 'A="one"; export A;'
want "-s words" "$(show -s -t s1 B)" 'B="two words"; export B;'
set_ -t s1 C "it's"
want "-s quote" "$(show -s -t s1 C)" "C=\"it's\"; export C;"
set_ -t s1 EMPTY ''
want "empty" "$(show -t s1 EMPTY)" EMPTY=
want "-s empty" "$(show -s -t s1 EMPTY)" 'EMPTY=""; export EMPTY;'
want "-s unknown" "$(err show-environment -s -t s1 NOPE)" "unknown variable: NOPE"

# -F expands the value as a format; without it the text stays.
set_ -F -t s1 D '#{session_name}-x'
want "-F" "$(show -t s1 D)" D=s1-x
set_ -t s1 E '#{session_name}-x'
want "no -F" "$(show -t s1 E)" 'E=#{session_name}-x'
set_ -F -t s1 F '#{bogus'
want "-F bad format" "$(show -t s1 F)" F=
set_ -F -t s1 FE ''
want "-F empty" "$(show -t s1 FE)" FE=

# -h: hidden; show-environment shows it only with -h.
set_ -h -t s1 H hidden
want "hidden" "$(show -t s1 H)" ""
want "-h" "$(show -h -t s1 H)" H=hidden
want "-h list" "$(show -h -t s1 | grep -E '^H=')" H=hidden
want "no -h list" "$(show -t s1 | grep -E '^H=')" ""
want "-h -s" "$(show -hs -t s1 H)" 'H="hidden"; export H;'
set_ -hF -t s1 HF '#{session_name}'
want "-h -F" "$(show -h -t s1 HF)" HF=s1
set_ -h -u -t s1 HF
want "-h -u" "$(err show-environment -h -t s1 HF)" "unknown variable: HF"

# -r: the variable is marked as removed; it is shown as -NAME, or unset NAME.
set_ -r -t s1 A
want "-r" "$(show -t s1 A)" -A
want "-r -s" "$(show -s -t s1 A)" "unset A;"
set_ -t s1 A back
want "set again" "$(show -t s1 A)" A=back

# -u: the variable is deleted (also one that is not there).
set_ -u -t s1 B
want "-u" "$(err show-environment -t s1 B)" "unknown variable: B"
set_ -u -t s1 NOPE
want "-u unknown" "$(err show-environment -t s1 NOPE)" "unknown variable: NOPE"

# Errors.
want "-r value" "$(err set-environment -r -t s1 A x)" "can't specify a value with -r"
want "-u value" "$(err set-environment -u -t s1 A x)" "can't specify a value with -u"
want "no value" "$(err set-environment -t s1 A2)" "no value specified"
want "no value -F" "$(err set-environment -F -t s1 A2)" "no value specified"
want "empty name" "$(err set-environment -t s1 '' v)" "empty variable name"
want "empty name -u" "$(err set-environment -u -t s1 '')" "empty variable name"
want "name with =" "$(err set-environment -t s1 'a=b' v)" "variable name contains ="
want "name with = no value" "$(err set-environment -t s1 'a=b')" "variable name contains ="
want "name with = -g" "$(err set-environment -g 'a=b' v)" "variable name contains ="
want "name with = -r" "$(err set-environment -r -t s1 'a=b')" "variable name contains ="
want "arguments" "$(err set-environment -t s1 A v w)" "command set-environment: too many arguments (need at most 2)"
want "no arguments" "$(err set-environment)" "command set-environment: too few arguments (need at least 1)"
want "bad session" "$(err set-environment -t nosuch A v)" "no such session: nosuch"
want "bad session show" "$(err show-environment -t nosuch)" "no such session: nosuch"
want "show arguments" "$(err show-environment x y)" "command show-environment: too many arguments (need at most 1)"
want "show flag" "$(err show-environment -x)" "command show-environment: unknown flag -x"

exit 0
