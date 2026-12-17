# Helpers for the customize-mode scripts that use bytes that are not valid UTF-8 (after
# customize-mode-common.inc).

LC_ALL=C.UTF-8
export LC_ALL

# screen_has WANT: wait until the screen of the client shows WANT (as `cat -v` prints it).
screen_has()
{
	i=0
	while [ "$i" -lt 50 ]; do
		capture | cat -v | grep -aqF -- "$1" && return 0
		sleep 0.2
		i=$((i + 1))
	done
	return 1
}

# wait_text WANT COMMAND...: wait until the output of the command, as `cat -v` prints it, is WANT.
wait_text()
{
	want=$1
	shift
	i=0
	while [ "$i" -lt 50 ]; do
		got=$("$@" 2>/dev/null | cat -v)
		[ "$got" = "$want" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	return 1
}

# editor VALUE: the editor of the option "editor" copies VALUE to the file that it gets.
editor()
{
	{
		echo '#!/bin/sh'
		printf 'printf "%%s" "%s" > "$1"\n' "$1"
	} >"$TMP/editor.sh" || fail "write the editor failed"
	chmod +x "$TMP/editor.sh" || fail "chmod the editor failed"
	$TMUX set-option -g editor "$TMP/editor.sh" || fail "set the editor failed"
}
