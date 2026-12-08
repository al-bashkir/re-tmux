#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# The data segments of the bar read /proc and /sys themselves (no process): the server reads them
# under the directory of RETMUX_TEST_SYSROOT, which this script fills with fixed values. battery is
# the label and the percent (`AC` with no battery, with the icon of the status on request, several
# batteries need no check here), cpu-usage is the busy percent since the last read (or the three
# load averages with @bar-cpu-usage-display-load), ram-usage is `RAM used/total`, time is a strftime
# format (@bar-time-format or the one built from the time options), uptime is the first item of the uptime of procps,
# cpu-arch is uname, tmux-ram-usage is the memory of the server and its children, sys-temp is the
# k10temp, coretemp or first thermal zone sensor, network-bandwidth is the speed of an interface
# (the default route's, or the option's) and network-vpn is the label when an interface has an IPv4
# address (else a fake tailscale that prints nothing is asked). A label is drawn as it is written. Each is a
# block in its own colours; with @bar-powerline on there is a join glyph between two blocks (the
# colour of the left one on the colour of the right one); a source that is missing gives no block
# and no glyph. With status off nothing is read, and the data shows again after status on.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
writer=
cleanup() {
	[ -z "$writer" ] || kill "$writer" 2>/dev/null
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$D"
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -ep -t0 2>&1 | tr '\033' E)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

E=$(printf '\033')
# row N: the row N of the screen counted from the bottom (1 is the last one), without the codes
# and the spaces at the end. styled_row N: the same with the codes.
row() { $TMUX2 capture-pane -p -t0 | tail -n "$1" | head -n 1 | sed 's/ *$//'; }
styled_row() { $TMUX2 capture-pane -ep -t0 | tail -n "$1" | head -n 1; }
# wait_row MESSAGE TEXT: wait until the bar (the last row) is TEXT.
wait_row() {
	want=$2
	wait_until "$1 (want: $2)" '[ "$(row 1)" = "$want" ]'
}
# colour KIND TEXT NTH: the last code of the kind (38 is the text colour, 48 the background) before
# the NTH TEXT of the last row.
colour() {
	styled_row 1 | awk -v t="$2" -v n="$3" '{
		pos = 0
		for (i = 0; i < n; i++) { p = index(substr($0, pos + 1), t); if (p == 0) exit; pos += p + length(t) - 1 }
		print substr($0, 1, pos - length(t))
	}' | grep -o "${E}\[$1;[0-9;]*m" | tail -n 1 | tr '\033' E
}
# colours_are TEXT NTH FG BG: the NTH TEXT has the text colour colourFG and the background colourBG.
colours_are() {
	[ "$(colour 38 "$1" "$2")" = "E[38;5;$3m" ] && [ "$(colour 48 "$1" "$2")" = "E[48;5;$4m" ]
}

# The values that the server reads: a battery of 87 percent that discharges, 16252928 kB of memory
# of which 9856000 kB can be used (6396928 kB are used: 6.1 GiB of 15 GiB), the load averages
# 0.52 0.58 0.59, and the CPU counters of a machine that is idle for 1000 ticks.
mkdir -p "$D/proc" "$D/sys/class/power_supply/BAT0" || exit 1
echo 87 >"$D/sys/class/power_supply/BAT0/capacity"
echo Discharging >"$D/sys/class/power_supply/BAT0/status"
printf 'MemTotal:       16252928 kB\nMemFree:         1000000 kB\nMemAvailable:    9856000 kB\nBuffers:         1 kB\n' >"$D/proc/meminfo"
echo '0.52 0.58 0.59 1/100 1' >"$D/proc/loadavg"
echo 'cpu  100 0 0 1000 0 0 0 0 0 0' >"$D/proc/stat"

stop_server $TMUX2
stop_server $TMUX

env RETMUX_TEST_SYSROOT="$D" $TMUX new -d -x80 -y24 -s main cat || fail "new failed"
$TMUX set -s escape-time 0 || fail "set failed"
# network-vpn asks `tailscale status` when no interface has its name: a fake that prints nothing is
# first in the PATH of the server, so the real tailscale (and the VPN of the machine) is never run.
mkdir "$D/fakebin" || exit 1
printf '#!/bin/sh\nexit 0\n' >"$D/fakebin/tailscale" || exit 1
chmod +x "$D/fakebin/tailscale" || exit 1
$TMUX set-environment -g PATH "$D/fakebin:/bin:/usr/bin" || fail "set-environment failed"
$TMUX set -g status-interval 1 || fail "set failed"
# The colours are numbers from the 256 colours, so a check reads them as they are.
$TMUX set -g @bar-style bg=colour236,fg=colour253 || fail "set failed"
$TMUX set -g @bar-battery-style bg=colour205,fg=colour16 || fail "set failed"
$TMUX set -g @bar-cpu-usage-style bg=colour208,fg=colour17 || fail "set failed"
$TMUX set -g @bar-ram-usage-style bg=colour117,fg=colour18 || fail "set failed"
$TMUX set -g @bar-time-style bg=colour60,fg=colour231 || fail "set failed"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'

# battery: the heart and the percent, in the colours of the segment, with a space on each side.
$TMUX set -g @bar battery || fail "set failed"
wait_row "the battery is not shown" " ♥87%"
colours_are '87%' 1 16 205 || fail "the battery has not the colours (16 on 205): $(colour 38 '87%' 1) $(colour 48 '87%' 1)"
# No battery: the no-battery label (`AC`), also when the file of the capacity is not there.
mv "$D/sys/class/power_supply/BAT0/capacity" "$D/sys/class/power_supply/BAT0/capacity.off" || fail "mv failed"
wait_row "no AC without the battery" " AC"
mv "$D/sys/class/power_supply/BAT0/capacity.off" "$D/sys/class/power_supply/BAT0/capacity" || fail "mv failed"
wait_row "the battery is not back" " ♥87%"
# The status icon (U+F0081, for 87 percent while it discharges) between the label and the percent.
$TMUX set -g @bar-battery-show-status on || fail "set failed"
icon=$(printf '\363\260\202\201')
wait_row "no icon of the status" " ♥$icon 87%"
$TMUX set -gu @bar-battery-show-status || fail "set failed"
# A label is drawn as it is written.
$TMUX set -g @bar-battery-label '#[x]%,}' || fail "set failed"
wait_row "the label is not literal" ' #[x]%,}87%'
$TMUX set -g @bar-battery-label false || fail "set failed"
wait_row "the label false is not no label" " 87%"
$TMUX set -gu @bar-battery-label || fail "set failed"
wait_row "the label is not back" " ♥87%"

# ram-usage: used and total in the form of free -h with B.
$TMUX set -g @bar ram-usage || fail "set failed"
wait_row "the memory is not shown" " RAM 6.1GB/15GB"
colours_are 'RAM' 1 18 117 || fail "the memory has not the colours (18 on 117)"
$TMUX set -g @bar-ram-usage-label 'M#,' || fail "set failed"
wait_row "the memory label is not literal" " M#, 6.1GB/15GB"
$TMUX set -gu @bar-ram-usage-label || fail "set failed"

# cpu-usage: the percent of the busy time since the last read, centred in 5 columns. The counters
# grow every 0.2 s by 25 busy and 75 idle ticks: it is 25 percent in each interval of reads. A
# first read has no earlier one: 0 percent.
$TMUX set -g @bar cpu-usage || fail "set failed"
wait_row "the CPU is not shown" " CPU   0%"
colours_are 'CPU' 1 17 208 || fail "the CPU has not the colours (17 on 208)"
(
	i=0
	while :; do
		i=$((i + 1))
		printf 'cpu  %d 0 0 %d 0 0 0 0 0 0\ncpu0 1 1 1 1\n' $((100 + i * 25)) $((1000 + i * 75)) >"$D/proc/stat.new" &&
			mv "$D/proc/stat.new" "$D/proc/stat"
		sleep 0.2
	done
) &
writer=$!
wait_row "the CPU is not 25 percent" " CPU  25%"
kill "$writer"
wait "$writer" 2>/dev/null
writer=
# A counter that goes back (a file of smaller numbers) is 0 percent, not a huge number.
echo 'cpu  1 0 0 1 0 0 0 0 0 0' >"$D/proc/stat"
wait_row "a smaller counter is not 0 percent" " CPU   0%"
# The load averages.
$TMUX set -g @bar-cpu-usage-display-load on || fail "set failed"
wait_row "the load is not shown" " CPU 0.52 0.58 0.59"
$TMUX set -g @bar-cpu-usage-label LOAD || fail "set failed"
wait_row "the CPU label is not changed" " LOAD 0.52 0.58 0.59"
$TMUX set -gu @bar-cpu-usage-label || fail "set failed"

# time: a strftime format. The format of the option is used as it is.
$TMUX set -g @bar time || fail "set failed"
$TMUX set -g @bar-time-format '%Y' || fail "set failed"
wait_row "the year is not shown" " $(date +%Y)"
colours_are "$(date +%Y)" 1 231 60 || fail "the time has not the colours (231 on 60)"
$TMUX set -gu @bar-time-format || fail "set failed"
# The format with the day before the month and the 24 hour clock, and no zone.
$TMUX set -g @bar-time-military true || fail "set failed"
$TMUX set -g @bar-time-day-month true || fail "set failed"
$TMUX set -g @bar-time-show-timezone false || fail "set failed"
wait_until "the time has not the day-month 24 hour form"'row 1 | grep -Eq "^ [A-Za-z]+ [0-9][0-9]/[0-9][0-9] [0-9][0-9]:[0-9][0-9]$"'
$TMUX set -g @bar-time-set-timezone 'MSK' || fail "set failed"
wait_until "the zone is not MSK" 'row 1 | grep -Eq "^ [A-Za-z]+ [0-9][0-9]/[0-9][0-9] [0-9][0-9]:[0-9][0-9] MSK$"'
$TMUX set -gu @bar-time-set-timezone || fail "set failed"
$TMUX set -g @bar-time-show-timezone true || fail "set failed"
wait_until "the zone of the system is not shown" 'row 1 | grep -Eq "^ [A-Za-z]+ [0-9][0-9]/[0-9][0-9] [0-9][0-9]:[0-9][0-9] [A-Za-z0-9+-]+$"'
$TMUX set -g @bar-time-format '%Y' || fail "set failed"

# uptime: the first item of the uptime of procps, after the label (5 days and 20 hours here).
echo '504000.50 100000.00' >"$D/proc/uptime"
$TMUX set -g @bar uptime || fail "set failed"
wait_row "the uptime is not shown" " UP 5 days"
echo '7200.25 100.00' >"$D/proc/uptime"
wait_row "the uptime is not 2:00" " UP 2:00"
rm "$D/proc/uptime" || fail "rm failed"
wait_row "the uptime is not gone" ""
$TMUX set -g @bar-uptime-label UPTIME || fail "set failed"
echo '90.00 100.00' >"$D/proc/uptime"
wait_row "the uptime label is not changed" " UPTIME 1 min"
$TMUX set -gu @bar-uptime-label || fail "set failed"

# cpu-arch: the machine of uname.
$TMUX set -g @bar cpu-arch || fail "set failed"
wait_row "the architecture is not shown" " ARCH $(uname -m)"

# tmux-ram-usage: the memory of the server and its children, rounded to GB, MB or kB.
$TMUX set -g @bar tmux-ram-usage || fail "set failed"
wait_until "the memory of tmux is not shown" 'row 1 | grep -Eq "^ MEM [0-9]+(GB|MB|kB)$"'
$TMUX set -g @bar-tmux-ram-usage-label 'M#,' || fail "set failed"
wait_until "the label of the memory of tmux is not literal" 'row 1 | grep -Eq "^ M#, [0-9]+(GB|MB|kB)$"'
$TMUX set -gu @bar-tmux-ram-usage-label || fail "set failed"

# sys-temp: the k10temp sensor, else coretemp, else the first thermal zone; a Raspberry Pi shows
# the zone with 'C. Nothing found: no block.
$TMUX set -g @bar sys-temp || fail "set failed"
$TMUX set -g @bar-sys-temp-style bg=colour120,fg=colour22 || fail "set failed"
wait_row "a missing sensor is not nothing" ""
mkdir -p "$D/sys/class/hwmon/hwmon0" "$D/sys/class/hwmon/hwmon1" "$D/sys/class/thermal/thermal_zone0" "$D/proc/device-tree" || exit 1
echo coretemp >"$D/sys/class/hwmon/hwmon0/name"
echo 45000 >"$D/sys/class/hwmon/hwmon0/temp1_input"
echo 52000 >"$D/sys/class/thermal/thermal_zone0/temp"
wait_row "coretemp is not shown" " 45.0°C"
colours_are '45.0' 1 22 120 || fail "the temperature has not the colours (22 on 120)"
echo k10temp >"$D/sys/class/hwmon/hwmon1/name"
echo 61300 >"$D/sys/class/hwmon/hwmon1/temp1_input"
wait_row "k10temp is not preferred" " 61.3°C"
rm "$D/sys/class/hwmon/hwmon1/name" "$D/sys/class/hwmon/hwmon1/temp1_input" || fail "rm failed"
echo 'Raspberry Pi 4 Model B' >"$D/proc/device-tree/model"
wait_row "the Raspberry Pi is not shown" " 52.0'C"
rm "$D/proc/device-tree/model" "$D/sys/class/hwmon/hwmon0/name" "$D/sys/class/hwmon/hwmon0/temp1_input" || fail "rm failed"
wait_row "the thermal zone is not shown" " 52.0°C"
rm "$D/sys/class/thermal/thermal_zone0/temp" || fail "rm failed"
wait_row "the missing zone is not nothing" ""

# network-bandwidth: the bytes of the interface of the default route over the real time between
# two reads. The first read has no earlier one: nothing moved.
mkdir -p "$D/proc/net" "$D/sys/class/net/eth9/statistics" || exit 1
printf 'Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\neth9\t00000000\t0100A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n' >"$D/proc/net/route"
echo 0 >"$D/sys/class/net/eth9/statistics/rx_bytes"
echo 0 >"$D/sys/class/net/eth9/statistics/tx_bytes"
$TMUX set -g @bar network-bandwidth || fail "set failed"
wait_row "the first read is not 0.00 B/s" " ↓   0.00 B/s  • ↑   0.00 B/s"
$TMUX set -g @bar-network-bandwidth-show-interface on || fail "set failed"
wait_row "the interface is not shown" " [eth9] ↓   0.00 B/s  • ↑   0.00 B/s"
$TMUX set -gu @bar-network-bandwidth-show-interface || fail "set failed"
(
	i=0
	while :; do
		i=$((i + 1))
		echo $((i * 10240)) >"$D/sys/class/net/eth9/statistics/rx.new" &&
			mv "$D/sys/class/net/eth9/statistics/rx.new" "$D/sys/class/net/eth9/statistics/rx_bytes"
		sleep 0.2
	done
) &
writer=$!
wait_until "the download is not in kB/s" 'row 1 | grep -Eq "^ ↓ +[0-9.]+ kB/s • ↑ +0.00 B/s$"'
kill "$writer"
wait "$writer" 2>/dev/null
writer=
# A counter that goes back (an interface that was reset) is 0, not a huge number.
echo 3000000000 >"$D/sys/class/net/eth9/statistics/rx_bytes"
wait_until "the big step is not shown" 'row 1 | grep -Eq "^ ↓ +[0-9.]+ [MG]B/s "'
echo 5 >"$D/sys/class/net/eth9/statistics/rx_bytes"
wait_row "a smaller counter is not 0.00 B/s" " ↓   0.00 B/s  • ↑   0.00 B/s"
# A new interface starts again, and one that is gone draws nothing.
mkdir -p "$D/sys/class/net/eth8/statistics" || exit 1
echo 100 >"$D/sys/class/net/eth8/statistics/rx_bytes"
echo 100 >"$D/sys/class/net/eth8/statistics/tx_bytes"
$TMUX set -g @bar-network-bandwidth-interface eth8 || fail "set failed"
wait_row "the new interface is not 0.00 B/s" " ↓   0.00 B/s  • ↑   0.00 B/s"
$TMUX set -g @bar-network-bandwidth-interface nonexist9 || fail "set failed"
wait_row "a missing interface is not nothing" ""
$TMUX set -g @bar-network-bandwidth-interface ../eth9 || fail "set failed"
wait_row "a path as the interface is not nothing" ""
$TMUX set -gu @bar-network-bandwidth-interface || fail "set failed"
rm "$D/proc/net/route" || fail "rm failed"
wait_row "no default route is not nothing" ""

# network-vpn: the label when the interface has an IPv4 address (the loopback has one); with
# verbose the label (a Nerd Font icon) and the address. An interface that is not there: no block.
$TMUX set -g @bar network-vpn || fail "set failed"
wait_row "a missing interface is not nothing" ""
$TMUX set -g @bar-network-vpn-interface lo || fail "set failed"
wait_row "the VPN is not shown" " VPN-ON"
$TMUX set -g @bar-network-vpn-verbose true || fail "set failed"
icon=$(printf '\363\260\214\230')
wait_row "the address of the VPN is not shown" " $icon 127.0.0.1"
$TMUX set -g @bar-network-vpn-label 'V#,' || fail "set failed"
wait_row "the label of the VPN is not literal" " V#,127.0.0.1"
$TMUX set -gu @bar-network-vpn-label || fail "set failed"
$TMUX set -g @bar-network-vpn-interface nonexist9 || fail "set failed"
wait_row "a missing VPN interface is not nothing" ""

# Powerline joins between the blocks: the colour of the left one on the colour of the right one,
# and the colour of the last one on the bar. The bar has the colour 236.
$TMUX set -g @bar-powerline on || fail "set failed"
$TMUX set -g @bar-separator-left '>' || fail "set failed"
$TMUX set -g @bar "battery cpu-usage ram-usage" || fail "set failed"
wait_row "the blocks have no joins" " ♥87% > CPU 0.52 0.58 0.59 > RAM 6.1GB/15GB >"
colours_are '>' 1 205 208 || fail "the first join has not the colours (205 on 208)"
colours_are '>' 2 208 117 || fail "the second join has not the colours (208 on 117)"
colours_are '>' 3 117 236 || fail "the last join has not the colours (117 on 236)"
# A source that is missing: no block and no glyph.
mv "$D/proc/meminfo" "$D/proc/meminfo.off" || fail "mv failed"
wait_row "the block of the memory is not gone" " ♥87% > CPU 0.52 0.58 0.59 >"
colours_are '>' 2 208 236 || fail "the join to the bar has not the colours (208 on 236)"
mv "$D/proc/loadavg" "$D/proc/loadavg.off" || fail "mv failed"
wait_row "the block of the load is not gone" " ♥87% >"
colours_are '>' 1 205 236 || fail "the join of the battery has not the colours (205 on 236)"
mv "$D/proc/meminfo.off" "$D/proc/meminfo" || fail "mv failed"
mv "$D/proc/loadavg.off" "$D/proc/loadavg" || fail "mv failed"
wait_row "the blocks are not back" " ♥87% > CPU 0.52 0.58 0.59 > RAM 6.1GB/15GB >"

# With status off the bar is not drawn (nothing is read); with status on the data is back.
$TMUX set -g status off || fail "set failed"
wait_until "the bar is still there" '! row 1 | grep -q "87%"'
$TMUX set -g status on || fail "set failed"
wait_row "the data is not back after status on" " ♥87% > CPU 0.52 0.58 0.59 > RAM 6.1GB/15GB >"

cleanup
exit 0
