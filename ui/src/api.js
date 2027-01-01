// Talks to the plugin code. Outside the IDE (no `window.openidea`) it uses sample data.
import { demo } from "./demo.js";

const ide = window.openidea;
const waiting = new Map();
let next = 0;
let changed;
/** Called when the board changes in the other place it is open (side panel or tab). */
export const onChanged = (fn) => (changed = fn);

ide?.onMessage((text) => {
  let reply;
  try {
    reply = JSON.parse(text);
  } catch {
    return;
  }
  if (reply.event) return void changed?.(reply);
  const call = waiting.get(reply.id);
  if (!call) return;
  waiting.delete(reply.id);
  clearTimeout(call.timer);
  reply.error ? call.reject(new Error(reply.error)) : call.resolve(reply.data);
});

export const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export const inIde = Boolean(ide);
export const mode = { demo: !inIde };

const unanswered = (op) =>
  op === "start"
    ? "The plugin didn't respond in time. Check the branch, the card and the Agents list or the terminal tabs before you start again."
    : "The plugin didn't respond. Refresh and try again.";

export function call(op, args = {}) {
  if (mode.demo) return demo(op, args);
  return new Promise((resolve, reject) => {
    // After a tab reload, old replies must not match new calls.
    const id = `${performance.timeOrigin}-${++next}`;
    const timer = setTimeout(() => {
      waiting.delete(id);
      reject(new Error(unanswered(op)));
    }, 90_000);
    waiting.set(id, { resolve, reject, timer });
    ide.postMessage(JSON.stringify({ id, op, args }));
  });
}
