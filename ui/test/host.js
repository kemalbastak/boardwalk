import { flushPromises, mount } from "@vue/test-utils";
import { onTestFinished, vi } from "vitest";

/**
 * Mounts the app against a fake IDE. `replies` maps an op to a value, an Error or a function of the
 * call's args that returns one; a function may return a pending promise to hold the reply.
 */
export async function openApp(replies) {
  const calls = [];
  const unknown = new Set();
  let wrapper;
  let deliver;

  const answer = async (op, args) => {
    if (!Object.hasOwn(replies, op)) {
      unknown.add(op);
      return new Error(`No reply for "${op}"`);
    }
    const reply = replies[op];
    return typeof reply === "function" ? reply(args) : reply;
  };

  onTestFinished(() => {
    wrapper?.unmount();
    delete window.openidea;
    localStorage.clear();
    if (unknown.size) throw new Error(`The app called ops without a reply: ${[...unknown].join(", ")}`);
  });

  window.openidea = {
    onMessage: (fn) => (deliver = fn),
    async postMessage(text) {
      const { id, op, args } = JSON.parse(text);
      calls.push({ op, args });
      const data = await answer(op, args);
      deliver(JSON.stringify(data instanceof Error ? { id, error: data.message } : { id, data }));
    },
  };
  // api.js reads window.openidea when it is imported.
  vi.resetModules();
  const { default: App } = await import("../src/App.vue");
  wrapper = mount(App, { attachTo: document.body });
  await flushPromises();

  return {
    wrapper,
    sent: (op) => calls.filter((c) => c.op === op).map((c) => c.args),
    async push(event) {
      deliver(JSON.stringify({ event: "changed", ...event }));
      await flushPromises();
    },
  };
}
