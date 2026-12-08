// Reports the session ID of pi and omp to the retmux pane they run in, at every session start
// (a new session, a resume, a fork), so retmux can restore the agent in its conversation.
// Copy this file to ~/.pi/agent/extensions/ and ~/.omp/agent/extensions/.
// @ts-nocheck

import { execFile } from "node:child_process";
import path from "node:path";

export default function (pi) {
  pi.on("session_start", (_event, ctx) => {
    const pane = process.env.TMUX_PANE;
    if (!pane) return;
    try {
      const sm = ctx.sessionManager;
      const file = sm.getSessionFile();
      const id = typeof file === "string" && path.isAbsolute(file) ? file : sm.getSessionId();
      if (typeof id !== "string" || id.length === 0) return;
      // No shell; the answer is of no use, and a slow or missing retmux must not stop the agent.
      execFile("retmux", ["set-agent-state", "-t", pane, "-i", id], { timeout: 2000 }, () => {});
    } catch {}
  });
}
