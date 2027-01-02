// Written by SuperBot for each run. Checks every tool call with `botctl guard` and adds connected apps.
import { spawn } from "node:child_process";

const { botctl, apps } = __CONFIG__;

function guard(tool_name, tool_input) {
  return new Promise((resolve) => {
    const p = spawn(botctl, ["guard"], { stdio: ["pipe", "ignore", "pipe"] });
    let why = "";
    p.stderr.on("data", (d) => (why += d));
    p.on("error", (e) => resolve(`The approval check failed: ${e.message}`));
    p.on("close", (code) => resolve(code === 0 ? null : why.trim() || "The approval check failed."));
    p.stdin.on("error", () => {});
    p.stdin.end(JSON.stringify({ tool_name, tool_input }));
  });
}

export default function (pi) {
  if (botctl) {
    pi.on("tool_call", async (e) => {
      const reason = await guard(e.toolName, e.input);
      if (reason) return { block: true, reason };
    });
  }
  for (const [name, url] of apps) pi.registerMcpServer(name, { url, headers: { Authorization: "Bearer ${BOT_TOKEN}" } });
}
