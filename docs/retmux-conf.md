# retmux.conf (retmux only)

Without `-f`, retmux reads the tmux configuration files and then these files,
if they exist: `/etc/retmux.conf`, `~/.retmux.conf`,
`$XDG_CONFIG_HOME/retmux/retmux.conf` and `~/.config/retmux/retmux.conf`. They
use the tmux command language. Put retmux-only settings and commands there,
so that your `tmux.conf` stays good for tmux 3.8. A setting in `retmux.conf`
wins over the same setting in `tmux.conf`. With `-f`, retmux reads only the
files that `-f` gives. `#{config_files}` lists only the tmux files, as in
tmux 3.8.
