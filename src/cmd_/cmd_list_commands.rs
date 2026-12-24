// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
//
// Permission to use, copy, modify, and distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
#![forbid(unsafe_code)]

use crate::*;

/// List all commands.
const LIST_COMMANDS_TEMPLATE: &[u8] =
    b"#{command_list_name}#{?command_list_alias, (#{command_list_alias}),} #{command_list_usage}";
/// The names and descriptions (-h).
const LIST_COMMANDS_HELP_TEMPLATE: &[u8] =
    b"#{p|#{command_list_name_width}:command_list_name} #{command_list_description}";
/// The usage, and the description below it (-hh).
const LIST_COMMANDS_VERBOSE_TEMPLATE: &[u8] = b"#{command_list_name}#{?command_list_alias, (#{command_list_alias}),} #{command_list_usage}\n    #{command_list_description}";

/// One line about each command (C keeps it in the command entry).
const COMMAND_DESCRIPTIONS: &[(&str, &str)] = &[
    ("attach-session", "Attach to an existing session."),
    ("bind-key", "Bind a key to one or more commands."),
    (
        "break-pane",
        "Move a pane into its own window or make it floating.",
    ),
    ("capture-pane", "Capture pane content."),
    ("choose-buffer", "Choose a paste buffer interactively."),
    ("choose-client", "Choose a client interactively."),
    ("choose-tree", "Browse sessions and windows interactively."),
    ("clear-history", "Clear a pane's history."),
    ("clear-prompt-history", "Clear interactive prompt history."),
    ("clock-mode", "Show a large clock in a pane."),
    ("command-prompt", "Open an interactive command prompt."),
    ("confirm-before", "Ask for confirmation before a command."),
    ("copy-mode", "Enter copy mode."),
    (
        "customize-mode",
        "Browse and edit options and key bindings.",
    ),
    ("delete-buffer", "Delete a paste buffer."),
    ("detach-client", "Detach one or more clients."),
    ("display-menu", "Display an interactive menu."),
    ("display-message", "Display a message or expand formats."),
    (
        "display-popup",
        "Create a floating pane (compatibility command).",
    ),
    ("display-panes", "Display pane numbers."),
    ("find-window", "Find windows by content or name."),
    ("has-session", "Check whether a session exists."),
    ("if-shell", "Run a command conditionally."),
    ("join-pane", "Move a pane into another window."),
    ("kill-pane", "Destroy one or more panes."),
    ("kill-server", "Stop the tmux server."),
    ("kill-session", "Destroy one or more sessions."),
    ("kill-window", "Destroy one or more windows."),
    ("last-pane", "Select the previously active pane."),
    ("last-window", "Select the previously active window."),
    ("link-window", "Link a window into another session."),
    ("list-buffers", "List paste buffers."),
    ("list-clients", "List connected clients."),
    ("list-commands", "List commands or show command syntax."),
    ("list-keys", "List key bindings."),
    ("list-panes", "List panes and their state."),
    ("list-sessions", "List sessions and their state."),
    ("list-windows", "List windows and their state."),
    ("load-buffer", "Load a file into a paste buffer."),
    ("lock-client", "Lock a client."),
    ("lock-server", "Lock every client."),
    ("lock-session", "Lock every client attached to a session."),
    ("move-pane", "Move a pane or reposition a floating pane."),
    ("move-window", "Move a window between sessions."),
    ("new-pane", "Create a floating pane."),
    ("new-session", "Create a new session."),
    ("new-window", "Create a window."),
    ("next-agent", "Select the next pane with an agent."),
    ("next-layout", "Select the next layout."),
    ("next-window", "Select the next window."),
    ("paste-buffer", "Paste a buffer into a pane."),
    ("pipe-pane", "Pipe pane input or output to a command."),
    ("previous-agent", "Select the previous pane with an agent."),
    ("previous-layout", "Select the previous layout."),
    ("previous-window", "Select the previous window."),
    ("refresh-client", "Refresh or resize a client."),
    ("rename-session", "Rename a session."),
    ("rename-window", "Rename a window."),
    ("resize-pane", "Resize or zoom a pane."),
    ("resize-window", "Resize a window."),
    ("respawn-pane", "Restart a pane's command."),
    ("respawn-window", "Restart every pane in a window."),
    ("rotate-window", "Rotate panes in a window."),
    ("run-shell", "Run a shell command."),
    ("save-buffer", "Save a paste buffer to a file."),
    ("select-layout", "Choose or apply a layout."),
    ("select-pane", "Select or mark a pane."),
    ("select-window", "Select a window."),
    ("send-keys", "Send keys to a pane or client."),
    ("send-prefix", "Send the prefix key to a pane."),
    ("server-access", "Manage access to the tmux server."),
    ("set-agent-state", "Set the agent state of a pane."),
    ("set-buffer", "Create or modify a paste buffer."),
    ("set-environment", "Set or remove an environment variable."),
    ("set-hook", "Set or remove a hook."),
    ("set-option", "Set a server, session, or pane option."),
    ("set-window-option", "Set a window option."),
    ("show-buffer", "Print a paste buffer."),
    ("show-environment", "Show environment variables."),
    ("show-hooks", "Show hooks."),
    ("show-messages", "Show server and client messages."),
    ("show-options", "Show server, session, or pane options."),
    ("show-prompt-history", "Show interactive prompt history."),
    ("show-window-options", "Show window options."),
    ("source-file", "Load commands from a configuration file."),
    ("split-window", "Create a new pane by splitting a window."),
    ("start-server", "Start the tmux server."),
    ("suspend-client", "Suspend a client."),
    ("swap-pane", "Swap two panes."),
    ("swap-window", "Swap two windows."),
    ("switch-client", "Switch a client to another session."),
    ("switch-mode", "Switch the active pane mode."),
    ("toggle-agents", "Show or hide the agents sidebar."),
    ("unbind-key", "Remove key bindings."),
    ("unlink-window", "Unlink a window from a session."),
    ("wait-for", "Wait for or signal named channels and events."),
];

fn command_description(name: &str) -> &'static str {
    COMMAND_DESCRIPTIONS
        .iter()
        .find(|(n, _)| *n == name)
        .map_or("", |&(_, description)| description)
}

pub static CMD_LIST_COMMANDS_ENTRY: cmd_entry = cmd_entry {
    name: "list-commands",
    alias: Some("lscm"),

    args: args_parse::new("F:h", 0, 1, None),
    usage: "[-h] [-F format] [command]",

    flags: cmd_flag::CMD_STARTSERVER.union(cmd_flag::CMD_AFTERHOOK),
    exec: CmdExec::Safe(cmd_list_commands),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_list_single_command(
    entry: &cmd_entry,
    ft: &mut FormatTree,
    template: &[u8],
    item: CmdqItemId,
) {
    ft.add("command_list_name", entry.name);
    ft.add("command_list_alias", entry.alias.unwrap_or_default());
    ft.add("command_list_usage", entry.usage);
    ft.add("command_list_description", command_description(entry.name));

    let line = ft.expand(template);
    if !line.is_empty() {
        cmdq_print_bytes_id(item, &line);
    }
}

fn cmd_list_commands(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;

    let template = args
        .flag_values(b'F')
        .last()
        .and_then(args_value::as_bytes)
        .unwrap_or_else(|| match args.has_count(b'h') {
            0 => LIST_COMMANDS_TEMPLATE,
            1 => LIST_COMMANDS_HELP_TEMPLATE,
            _ => LIST_COMMANDS_VERBOSE_TEMPLATE,
        });

    let only = match args.string(0) {
        None => None,
        Some(command) => match cmd_find(command.to_bytes()) {
            Ok(entry) => Some(entry),
            Err(cause) => {
                cmdq_error_bytes_id(item, &cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        },
    };

    let mut ft = FormatTree::new(
        cmdq_get_client_id(item),
        Some(item),
        FORMAT_NONE,
        format_flags::empty(),
    );
    ft.defaults(None, None, None, None);
    let width = match only {
        Some(entry) => entry.name.len(),
        None => CMD_TABLE.iter().map(|e| e.name.len()).max().unwrap_or(0),
    };
    ft.add("command_list_name_width", width);

    match only {
        Some(entry) => cmd_list_single_command(entry, &mut ft, template, item),
        None => {
            for entry in CMD_TABLE {
                cmd_list_single_command(entry, &mut ft, template, item);
            }
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_command_has_a_description() {
        for entry in CMD_TABLE {
            assert!(
                !command_description(entry.name).is_empty(),
                "{}",
                entry.name
            );
        }
        assert_eq!(COMMAND_DESCRIPTIONS.len(), CMD_TABLE.len());
    }
}
