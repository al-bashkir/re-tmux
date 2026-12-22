#!/bin/sh
# Fails on tmux 3.8 on purpose: REP can go on to the next line.

# What the control characters, the escape sequences and the CSI commands leave in
# a pane: the text, the cursor, the scroll region and the modes. A command with
# no parameter, with a zero and with a parameter that is too large gives the
# same result as in tmux 3.8, except for REP.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

exit_status=0
W=10
H=5

# start NAME SEQUENCE: write SEQUENCE to a new pane, and wait until it has read it.
start() {
	$TMUX new-session -d -s "$1" -x$W -y$H \
	    "printf '$2\\033]2;done\\007'; sleep 60" || exit 1
	n=0
	while [ "$($TMUX display-message -p -t "$1:" '#{pane_title}')" != done ]; do
		n=$((n + 1))
		[ $n -gt 100 ] && break
		sleep 0.1
	done
}

# probe NAME SEQUENCE WANT: write SEQUENCE to a new pane and compare what the
# pane shows. WANT has the lines of the pane (a tab as "~", the end of each line
# cut, empty lines at the end dropped, "|" after each line), the cursor, the
# scroll region and the flags of the modes in this order: insert, cursor keys,
# keypad, wrap, origin, cursor shown, alternate screen, bracketed paste, mouse
# (standard, button, any, utf8, sgr).
probe() {
	name=$1
	seq=$2
	want=$3

	start "$name" "$seq"
	text=$($TMUX capture-pane -p -t "$name:" |
	    awk '{ gsub(/\t/, "~"); sub(/ +$/, ""); l[NR] = $0; if ($0 != "") last = NR }
	        END { for (i = 1; i <= last; i++) printf "%s|", l[i] }')
	state=$($TMUX display-message -p -t "$name:" \
	    '#{cursor_x},#{cursor_y} #{scroll_region_upper}-#{scroll_region_lower} #{insert_flag}#{keypad_cursor_flag}#{keypad_flag}#{wrap_flag}#{origin_flag}#{cursor_flag}#{alternate_on}#{bracket_paste_flag}#{mouse_standard_flag}#{mouse_button_flag}#{mouse_all_flag}#{mouse_utf8_flag}#{mouse_sgr_flag}')
	got="$text $state"
	if [ "$got" != "$want" ]; then
		echo "FAIL $name: got '$got' want '$want'"
		exit_status=1
	fi
	$TMUX kill-session -t "$name"
}

# Control characters.
probe bs 'abc\bd' 'abd| 3,0 0-4 0001010000000'
probe tab 'a\tb\tc' 'a~bc| 10,0 0-4 0001010000000'
probe tab-end '123456789\tx' '123456789x| 10,0 0-4 0001010000000'
probe lf-cr 'ab\ncd\rx' 'ab|xd| 1,1 0-4 0001010000000'
probe vt-ff 'a\013b\014c' 'a| b|  c| 3,2 0-4 0001010000000'

# Escape sequences.
probe ind-nel-ri 'a\033Db\033Ec\033M\033Md' 'ad| b|c| 2,0 0-4 0001010000000'
probe hts-tbc 'a\033H\033[3g\r\tb' 'a        b| 10,0 0-4 0001010000000'
probe decsc 'a\0337\033[3;3Hb\0338c' 'ac||  b| 2,0 0-4 0001010000000'
probe deckpam '\033=' ' 0,0 0-4 0011010000000'
probe deckpnm '\033=\033>' ' 0,0 0-4 0001010000000'
probe ris 'abc\033[?25l\033[?7l\033[4h\033c' ' 0,0 0-4 0001010000000'
probe decaln '\033#8' 'EEEEEEEEEE|EEEEEEEEEE|EEEEEEEEEE|EEEEEEEEEE|EEEEEEEEEE| 0,0 0-4 0001010000000'
probe esc-unknown 'a\033Zb' 'ab| 2,0 0-4 0001010000000'

# Cursor movement, with the default, with 0 and with a large count.
probe cuu 'a\n\n\n\033[2Ab\033[0Ac\033[99Ad' 'acd|b| 3,0 0-4 0001010000000'
probe cud 'a\033[2Bb\033[0Bc\033[99Bd' 'a|| b|  c|   d| 4,4 0-4 0001010000000'
probe cuf 'a\033[2Cb\033[0Cc\033[99Cd' 'a  b c   d| 10,0 0-4 0001010000000'
probe cub 'abcde\033[2Dx\033[0Dy\033[99Dz' 'zbcye| 1,0 0-4 0001010000000'
probe cnl 'ab\033[2Ec\033[Ed' 'ab||c|d| 1,3 0-4 0001010000000'
probe cpl '\n\n\nab\033[2Fc\033[Fd' 'd|c||ab| 1,0 0-4 0001010000000'
probe cup 'a\033[2;3Hb\033[;5Hc\033[4;Hd\033[0;0He\033[3;4ff' 'e   c|  b|   f|d| 4,2 0-4 0001010000000'
probe hpa 'a\033[5Gb\033[3`c\033[0Gd\033[99Ge' 'd c b    e| 10,0 0-4 0001010000000'
probe vpa 'a\033[3db\033[0dc\033[99dd' 'a c|| b||   d| 4,4 0-4 0001010000000'
probe cbt 'a\tb\tc\033[Zd\033[2Ze' 'e~dc| 1,0 0-4 0001010000000'
probe cbt-zero 'a\tb\033[0Zc' 'a~c| 9,0 0-4 0001010000000'

# Erase and edit.
probe ed0 'abc\ndef\033[2;2H\033[0J' 'abc|d| 1,1 0-4 0001010000000'
probe ed1 'abc\ndef\033[2;2H\033[1J' '|  f| 1,1 0-4 0001010000000'
probe ed2 'abc\ndef\033[2J' ' 3,1 0-4 0001010000000'
probe ed3 'abc\ndef\033[3J' 'abc|def| 3,1 0-4 0001010000000'
probe ed-unknown 'abc\033[9Jd' 'abcd| 4,0 0-4 0001010000000'
probe el0 'abcdef\033[4G\033[0K' 'abc| 3,0 0-4 0001010000000'
probe el1 'abcdef\033[4G\033[1K' '    ef| 3,0 0-4 0001010000000'
probe el2 'abcdef\033[2K' ' 6,0 0-4 0001010000000'
probe ich 'abcdef\r\033[2@\033[0@x' 'x  abcdef| 1,0 0-4 0001010000000'
probe dch 'abcdef\r\033[2P\033[0Px' 'xef| 1,0 0-4 0001010000000'
probe ech 'abcdef\r\033[2X\033[0Xx' 'x cdef| 1,0 0-4 0001010000000'
probe il 'a\nb\nc\033[2;1H\033[LX\033[0LY' 'a| Y|X|b|c| 2,1 0-4 0001010000000'
probe dl 'a\nb\nc\033[2;1H\033[MX\033[0MY' 'a| Y| 2,1 0-4 0001010000000'
probe su 'a\nb\nc\033[SX\033[0SY' 'c| X|  Y| 3,2 0-4 0001010000000'
probe sd 'a\nb\nc\033[TX\033[0TY' '||a Y|bX|c| 3,2 0-4 0001010000000'
probe rep 'x\033[3by' 'xxxxy| 5,0 0-4 0001010000000'
probe rep-none '\033[3by' 'y| 1,0 0-4 0001010000000'
probe rep-wrap 'ab\033[99b' 'abbbbbbbbb|bbbbbbbbbb| 10,1 0-4 0001010000000'

# The alternate screen keeps the cursor column when the pane becomes narrower:
# at column 15 of 10, REP has 5 columns to the end of the next line.
$TMUX new-session -d -s rep-past -x20 -y$H \
    "stty raw -echo; printf '\\033[?1049h\\033[1;15Ha'; head -c1 >/dev/null; printf '\\033[1000b'; exec cat" || exit 1
# wait_cursor WANT: wait until the cursor of the pane is at WANT.
wait_cursor() {
	n=0
	while [ "$($TMUX display-message -p -t rep-past: '#{cursor_x},#{cursor_y}')" != "$1" ]; do
		n=$((n + 1))
		[ $n -gt 100 ] && { echo "FAIL rep-past: cursor is not at $1"; exit_status=1; break; }
		sleep 0.1
	done
}
wait_cursor 15,0
$TMUX resize-window -t rep-past: -x$W -y$H || exit 1
$TMUX send-keys -t rep-past: x
wait_cursor 5,1
$TMUX kill-session -t rep-past

# Tab stops and the scroll region.
probe tbc0 'a\tb\033[0g\r\t\tc' 'a~bc| 10,0 0-4 0001010000000'
probe tbc3 '\033[3g\tx' '~x| 10,0 0-4 0001010000000'
probe decstbm 'a\nb\nc\nd\ne\033[2;4r\033[4;1H\nX' 'a|c|d|X|e| 1,3 1-3 0001010000000'
probe decstbm-reset '\033[2;4r\033[r' ' 0,0 0-4 0001010000000'
probe decstbm-bad '\033[4;2r\033[0;0r' ' 0,0 0-4 0001010000000'

# Cursor style and modes.
probe decscusr '\033[5 q' ' 0,0 0-4 0001010000000'
probe sm-irm 'abc\r\033[4hx\033[4ly' 'xybc| 2,0 0-4 0001010000000'
probe sm-irm-set 'abc\033[4h' 'abc| 3,0 0-4 1001010000000'
probe rm-unknown '\033[99h\033[99l' ' 0,0 0-4 0001010000000'
probe decckm '\033[?1h' ' 0,0 0-4 0101010000000'
probe decckm-off '\033[?1h\033[?1l' ' 0,0 0-4 0001010000000'
probe deccolm 'abc\033[?3h' ' 0,0 0-4 0001010000000'
probe deccolm-off 'abc\033[?3l' ' 0,0 0-4 0001010000000'
probe decom 'abc\033[2;4r\033[?6hx' 'abc|x| 1,1 1-3 0001110000000'
probe decom-off '\033[2;4r\033[?6h\033[?6lx' 'x| 1,0 1-3 0001010000000'
probe decawm '\033[?7l123456789abc' '123456789c| 9,0 0-4 0000010000000'
probe decawm-on '\033[?7l\033[?7h123456789abc' '123456789a|bc| 2,1 0-4 0001010000000'
probe tcem '\033[?25l' ' 0,0 0-4 0001000000000'
probe tcem-on '\033[?25l\033[?25h' ' 0,0 0-4 0001010000000'
probe mouse-standard '\033[?1000h' ' 0,0 0-4 0001010010000'
probe mouse-button '\033[?1002h' ' 0,0 0-4 0001010001000'
probe mouse-any '\033[?1003h' ' 0,0 0-4 0001010000100'
probe mouse-off '\033[?1003h\033[?1000l' ' 0,0 0-4 0001010000000'
probe mouse-modes '\033[?1005h\033[?1006h' ' 0,0 0-4 0001010000011'
probe focus '\033[?1004h' ' 0,0 0-4 0001010000000'
probe bracketed '\033[?2004h' ' 0,0 0-4 0001010100000'
probe alt-47 'main\033[?47halt' '    alt| 7,0 0-4 0001011000000'
probe alt-47-off 'main\033[?47halt\033[?47l' 'main| 7,0 0-4 0001010000000'
probe alt-1047 'main\033[?1047halt\033[?1047l' 'main| 7,0 0-4 0001010000000'
probe alt-1049 'main\033[?1049halt\033[?1049lx' 'mainx| 5,0 0-4 0001010000000'
probe private-unknown '\033[?9999h\033[?9999l' ' 0,0 0-4 0001010000000'

# A command that is not known, a colon list on a command that takes numbers and
# a number that is too large.
probe csi-unknown 'a\033[5!zb' 'ab| 2,0 0-4 0001010000000'
probe csi-colon 'a\033[1:2Hb' 'ab| 2,0 0-4 0001010000000'
probe csi-long 'a\033[111111111111111111111Hb' 'ab| 2,0 0-4 0001010000000'

# sgr PARAMETERS WANT: the pane shows x after the SGR command with PARAMETERS.
# WANT is what capture-pane -e prints for the line (the escape as "^").
sgr() {
	start sgr "\\033[$1mx"
	got=$($TMUX capture-pane -pe -t sgr: | head -1 | tr '\033' '^')
	if [ "$got" != "$2" ]; then
		echo "FAIL sgr $1: got '$got' want '$2'"
		exit_status=1
	fi
	$TMUX kill-session -t sgr
}

# Attributes.
sgr '' 'x'
sgr '0' 'x'
sgr '1' '^[1mx^[0m'
sgr '2' '^[2mx^[0m'
sgr '3' '^[3mx^[0m'
sgr '4' '^[4mx^[0m'
sgr '5' '^[5mx^[0m'
sgr '6' '^[5mx^[0m'
sgr '7' '^[7mx^[0m'
sgr '8' '^[8mx^[0m'
sgr '9' '^[9mx^[0m'
sgr '21' '^[4:2mx^[0m'
sgr '1;4;22;24' 'x'
sgr '3;23' 'x'
sgr '5;25' 'x'
sgr '7;27' 'x'
sgr '8;28' 'x'
sgr '9;29' 'x'
sgr '53' '^[5:3mx^[0m'
sgr '53;55' 'x'
sgr '1;0;3' '^[3mx^[0m'
sgr ';1' '^[1mx^[0m'
sgr '1;;3' '^[3mx^[0m'

# Colours.
sgr '30' '^[30mx^[39m'
sgr '37' '^[37mx^[39m'
sgr '31;39' 'x'
sgr '40' '^[40mx^[49m'
sgr '47' '^[47mx^[49m'
sgr '41;49' 'x'
sgr '90' '^[90mx^[39m'
sgr '97' '^[97mx^[39m'
sgr '100' '^[100mx^[49m'
sgr '107' '^[107mx^[49m'
sgr '1;31;42' '^[1m^[31m^[42mx^[0m'
sgr '38;5;200' '^[38;5;200mx^[39m'
sgr '48;5;7' '^[48;5;7mx^[49m'
sgr '58;5;9' '^[58;5;9mx^[0m'
sgr '38;5;300' 'x'
sgr '38;5' 'x'
sgr '38;2;10;20;30' '^[38;2;10;20;30mx^[39m'
sgr '48;2;1;2;3' '^[48;2;1;2;3mx^[49m'
sgr '58;2;4;5;6;59' 'x'
sgr '58;2;4;5;6' '^[58;2;4;5;6mx^[0m'
sgr '38;2;1;2' '^[1;2mx^[0m'
sgr '38;2;300;2;3' '^[2;3mx^[0m'
sgr '38' 'x'
sgr '38;9;1' '^[1mx^[0m'

# Parameters with colons.
sgr '4:0' 'x'
sgr '4:1' '^[4mx^[0m'
sgr '4:2' '^[4:2mx^[0m'
sgr '4:3' '^[4:3mx^[0m'
sgr '4:4' '^[4:4mx^[0m'
sgr '4:5' '^[4:5mx^[0m'
sgr '4:9' 'x'
sgr '4:1:2' 'x'
sgr '38:2::10:20:30' '^[38;2;10;20;30mx^[39m'
sgr '38:2:10:20:30' '^[38;2;10;20;30mx^[39m'
sgr '48:2::1:2:3' '^[48;2;1;2;3mx^[49m'
sgr '58:2::1:2:3' '^[58;2;1;2;3mx^[0m'
sgr '38:5:200' '^[38;5;200mx^[39m'
sgr '48:5:7' '^[48;5;7mx^[49m'
sgr '58:5:9' '^[58;5;9mx^[0m'
sgr '38:5:300' 'x'
sgr '38:5' 'x'
sgr '38:2:300:2:3' 'x'
sgr '38:2::1:2:3:4:5' 'x'
sgr '1:2:3:4:5:6:7:8:9' 'x'
sgr '1;4:3;31' '^[1;4:3m^[31mx^[0m'

$TMUX kill-server 2>/dev/null
exit $exit_status
