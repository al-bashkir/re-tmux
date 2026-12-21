#compdef retmux tmux

# zsh completion of retmux and tmux (`retmux completion zsh` prints this file).
#
# The commands, their flags and the kinds of their arguments come from the usage texts of the
# program on the line, so they fit its version. The functions use two variables of _retmux: $prog,
# the program, and $server, the -L or -S of the line.

# The commands that retmux runs in the client. `list-commands` does not have them.
_retmux_client_commands=(
  'completion shell'
  'list-saves '
  'restore-save number'
  'setup-agents [agent ...]'
)

# The usage lines of all commands, or of the command (an alias or a prefix is enough) $1.
# list-commands needs a server: it gets one of its own with no configuration, because a start of
# the server of the user would run the configuration and could restore sessions. The second try is
# for the server of the call before, which refuses a client while it exits.
_retmux_usage() {
  command $prog -L completion -f /dev/null list-commands "$@" 2>/dev/null ||
    command $prog -L completion -f /dev/null list-commands "$@" 2>/dev/null
  if [[ $prog == retmux ]]; then
    print -rl -- ${(M)_retmux_client_commands:#${1:+${(b)1} }*}
  fi
}

# Ask the server of the line; -N does not start one.
_retmux_ask() {
  command $prog -N $server "$@" 2>/dev/null
}

# Offer the objects that a list command ($4 and more) prints: the format $2 is the word, and the
# format $3 is a text to show beside it.
_retmux_objects() {
  local label=$1 word=$2 text=$3 expl
  shift 3
  local -a names=(${(f)"$(_retmux_ask "$@" -F $word)"})
  local -a shown=(${(f)"$(_retmux_ask "$@" -F "$word  $text")"})
  _wanted -V objects expl $label compadd -l -d shown -a names
}

# Offer the names (the text before the first space or [) that show commands print.
_retmux_names() {
  local label=$1 args expl
  shift
  local -aU names
  for args; do
    names+=(${${(f)"$(_retmux_ask ${=args})"}%%[ =\[]*})
  done
  _wanted names expl $label compadd -a names
}

# Offer the values of an argument that a usage text calls $1.
_retmux_value() {
  local expl
  case $1 in
    command) _retmux_commands ;;
    shell-command) _cmdstring ;;
    *directory) _directories ;;
    file|path|socket-path) _files ;;
    socket-name)
      _wanted sockets expl socket compadd ${TMUX_TMPDIR:-/tmp}/$prog-$UID/*~*/completion(N=:t) ;;
    *-session)
      _retmux_objects session '#{session_name}' '#{session_windows} windows' list-sessions ;;
    (target|src|dst|source)-window)
      _retmux_objects window '#{session_name}:#{window_index}' '#{window_name}' list-windows -a ;;
    *-pane)
      _retmux_objects pane '#{session_name}:#{window_index}.#{pane_index}' \
        '#{pane_current_command} #{pane_title}' list-panes -a ;;
    target-client)
      _retmux_objects client '#{client_name}' '#{session_name}' list-clients ;;
    buffer-name)
      _retmux_objects buffer '#{buffer_name}' '#{buffer_sample}' list-buffers ;;
    option) _retmux_names option 'show-options -s' 'show-options -g' 'show-options -gw' ;;
    hook) _retmux_names hook 'show-hooks -g' 'show-hooks -gw' ;;
    variable) _retmux_names variable 'show-environment -g' ;;
    key-table) _wanted tables expl 'key table' compadd root prefix copy-mode copy-mode-vi ;;
    prompt-type) _wanted types expl 'prompt type' compadd command search target window-target ;;
    layout-name)
      _wanted layouts expl layout compadd even-horizontal even-vertical main-horizontal \
        main-horizontal-mirrored main-vertical main-vertical-mirrored tiled ;;
    shell) _wanted shells expl shell compadd bash zsh ;;
    *) _message -e values ${1//-/ } ;;
  esac
}

# Offer the commands with their usage, or the aliases if no command matches.
_retmux_commands() {
  local line
  local -a names short match mbegin mend
  for line in ${(f)"$(_retmux_usage)"}; do
    if [[ $line == (#b)([^ ]##)' ('([^\)]##)') '(*) ]]; then
      names+=("$match[1]:$match[3]")
      short+=("$match[2]:$match[1] $match[3]")
    else
      names+=("${line%% *}:${line#* }")
    fi
  done
  _describe -t commands command names || _describe -t aliases alias short
}

# Set $specs to the _arguments specs of a usage text: flags ([-abc]), flags with a value
# ([-t target-pane]), then the other arguments. _arguments evaluates an action, so a kind of
# argument is quoted in it (user|group).
_retmux_specs() {
  local rest=$1 kind last arg
  local -a match mbegin mend
  specs=()
  while [[ $rest == (#b)[[:space:]]#'[-'([^\] ]##)(' '[^\]]##|)']'(*) ]]; do
    rest=$match[3]
    kind=${match[2]# }
    if [[ -n $kind ]]; then
      # * because -e can be given more than once.
      specs+=("*-$match[1]+:${${kind//-/ }//:/\\:}: _retmux_value ${${(q)kind}//:/\\:}")
    else
      specs+=(-${^${(s::)match[1]}})
    fi
  done
  for arg in ${=rest}; do
    kind=${arg//[\[\]]/}
    case $kind in
      argument)
        # A command and its arguments as separate words.
        if [[ $last == command ]]; then
          specs[-1]='*:::command: _retmux_command'
        else
          specs[-1]='*:::shell command: _cmdambivalent'
        fi
        break ;;
      ...) specs[-1]="*${specs[-1]}" ;;
      *) specs+=(":${${kind//-/ }//:/\\:}: _retmux_value ${${(q)kind}//:/\\:}") ;;
    esac
    last=$kind
  done
}

# Complete a command and its arguments: they are all of $words.
_retmux_command() {
  local usage
  local -a specs
  if (( CURRENT == 1 )); then
    _retmux_commands
    return
  fi
  usage=${"$(_retmux_usage ${(Q)words[1]})"%%$'\n'*}
  if [[ -z $usage ]]; then
    _message "unknown command: $words[1]"
    return 1
  fi
  _retmux_specs "${${usage#* }#\(*\) }"
  _arguments -s -S -A '-*' : $specs
}

_retmux() {
  # The program of that name in $PATH, also for a line with a path: Tab must not run ./tmux.
  local curcontext=$curcontext state line usage prog=${${(Q)words[1]}:t} ret=1
  local -a state_descr specs server
  local -A opt_args
  integer i
  usage=$(command $prog -h 2>&1)
  _retmux_specs "${${usage#*usage: * }%\[command *}"
  _arguments -C -s -S -A '-*' : $specs '*:::command:->command' && ret=0
  if [[ $state == command ]]; then
    if [[ -n $opt_args[-S] ]]; then
      server=(-S ${~${(Q)opt_args[-S]}})
    elif [[ -n $opt_args[-L] ]]; then
      server=(-L ${(Q)opt_args[-L]})
    fi
    # A new command starts after \;.
    i=${${(@Q)words[1,CURRENT-1]}[(I)*;]}
    if (( i )); then
      shift i words
      (( CURRENT -= i ))
    fi
    _retmux_command && ret=0
  fi
  return ret
}

if [[ $funcstack[1] == _retmux ]]; then
  _retmux "$@"
else
  compdef _retmux retmux tmux
fi
