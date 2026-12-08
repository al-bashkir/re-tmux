// Reports the session that the opencode TUI shows to the retmux pane it runs in, so retmux can
// restore opencode in that conversation. A TUI plugin, not a server plugin: one opencode server
// can serve the TUIs of many panes, and only the TUI knows its pane and its screen.
// For opencode 2.x. Copy this file to ~/.config/opencode/ and add "./retmux-tui-session.js" to
// the "plugin" list of ~/.config/opencode/tui.jsonc (or tui.json).

import { execFile } from "node:child_process";

export default {
  id: "retmux.session",
  setup(api) {
    const pane = process.env.TMUX_PANE;
    if (!pane) return;
    let reported;

    // The top session of `id` (a subagent runs in a child session); none when a session on the
    // way is not loaded yet, or for a loop.
    function top(id) {
      const seen = new Set();
      while (typeof id === "string" && !seen.has(id)) {
        seen.add(id);
        const session = api.data.session.get(id);
        if (!session) return undefined;
        if (!session.parentID) return id;
        id = session.parentID;
      }
      return undefined;
    }

    function check() {
      try {
        const route = api.ui.router.current();
        const id = route?.type === "session" ? top(route.sessionID) : undefined;
        if (!id || id === reported) return;
        reported = id;
        // No shell; the answer is of no use, and a slow or missing retmux must not stop the TUI.
        execFile("retmux", ["set-agent-state", "-t", pane, "-i", id], { timeout: 2000 }, () => {});
      } catch {}
    }

    check();
    const timer = setInterval(check, 1000);
    timer.unref?.();
    api.lifecycle?.onDispose?.(() => clearInterval(timer));
  },
};
