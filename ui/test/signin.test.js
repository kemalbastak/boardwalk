// @vitest-environment node
import { describe, expect, it } from "vitest";
import { createSignIn } from "../src/signin.js";

const waiting = { state: "waiting" };
const finish = { state: "finish" };
const connected = { state: "connected", warning: null };
const sites = [{ cloudId: "a", name: "Team A", address: "a.atlassian.net" }, { cloudId: "b", name: "Team B", address: "b.atlassian.net" }];
const choose = { state: "choose", sites };
const settled = () => new Promise((resolve) => setImmediate(resolve));

/** `script` maps an op to its replies in order: a value, an Error or a promise that holds the reply. */
function open(script, wait = async () => {}) {
  const calls = [];
  const states = [];
  const waits = [];
  const signIn = createSignIn(
    async (op, args) => {
      calls.push([op, args]);
      states.push(signIn.state.value);
      if (!script[op]?.length) throw new Error(`No reply for "${op}"`);
      const reply = await script[op].shift();
      if (reply instanceof Error) throw reply;
      return reply;
    },
    (ms) => {
      waits.push(ms);
      return wait(ms);
    },
  );
  return { ...signIn, calls, states, waits, ops: () => calls.map(([op]) => op) };
}

it("polls every 2 seconds and finishes", async () => {
  const app = open({ signIn: [waiting], signInPoll: [waiting, waiting, finish], signInFinish: [{ ...connected, warning: "Check it." }] });

  expect(await app.start("jira")).toEqual({ warning: "Check it." });
  expect(app.waits).toEqual([2000, 2000, 2000]);
  expect(app.calls).toEqual([["signIn", { tracker: "jira" }], ["signInPoll", {}], ["signInPoll", {}], ["signInPoll", {}], ["signInFinish", {}]]);
  expect(app.states).toEqual(["opening", "waiting", "waiting", "waiting", "finishing"]);
  expect(app.state.value).toBe("idle");
});

describe("stops after an error or idle", () => {
  const refused = new Error("Sign-in timed out.");

  it.each([
    ["error in signIn", { signIn: [refused] }],
    ["error in signInPoll", { signIn: [waiting], signInPoll: [refused] }],
    ["error in signInFinish", { signIn: [finish], signInFinish: [refused] }],
  ])("%s", async (_, script) => {
    const app = open(script);
    await expect(app.start("jira")).rejects.toThrow(refused.message);
    expect(app.state.value).toBe("idle");
    expect(app.ops()).toEqual(Object.keys(script));
  });

  it.each([
    ["idle in signInPoll", { signIn: [waiting], signInPoll: [{ state: "idle" }] }],
    ["idle in signInFinish", { signIn: [finish], signInFinish: [{ state: "idle" }] }],
  ])("%s", async (_, script) => {
    const app = open(script);
    expect(await app.start("jira")).toBeNull();
    expect(app.state.value).toBe("idle");
    expect(app.ops()).toEqual(Object.keys(script));
  });
});

describe("cancel ignores whatever arrives later", () => {
  it.each([["finish", finish], ["an error", new Error("Too late.")]])("%s, while a poll is held", async (_, late) => {
    const poll = Promise.withResolvers();
    const again = Promise.withResolvers();
    const app = open({ signIn: [waiting, again.promise], signInPoll: [poll.promise], signInCancel: [new Error("Not reachable.")] });
    const first = app.start("jira");
    await settled();

    app.cancel();
    expect(app.state.value).toBe("idle");
    const second = app.start("jira");
    poll.resolve(late);
    expect(await first).toBeNull();
    expect(app.state.value).toBe("opening");
    expect(app.ops()).toEqual(["signIn", "signInPoll", "signInCancel", "signIn"]);

    again.resolve({ state: "idle" });
    expect(await second).toBeNull();
  });

  it("while it waits for the next poll", async () => {
    const pause = Promise.withResolvers();
    const app = open({ signIn: [waiting], signInCancel: [null] }, () => pause.promise);
    const done = app.start("jira");
    await settled();

    app.cancel();
    pause.resolve();
    expect(await done).toBeNull();
    expect(app.ops()).toEqual(["signIn", "signInCancel"]);
  });

  it("while a site is chosen", async () => {
    const held = Promise.withResolvers();
    const app = open({ signIn: [choose], signInFinish: [held.promise], signInCancel: [null] });
    await app.start("jira");
    const done = app.choose("b");
    expect(app.state.value).toBe("finishing");

    app.cancel();
    expect(app.ops()).toEqual(["signIn", "signInFinish", "signInCancel"]);
    expect([app.state.value, app.sites.value]).toEqual(["idle", []]);
    held.resolve(connected);
    expect(await done).toBeNull();
    expect(app.state.value).toBe("idle");
  });
});

it("starts once", async () => {
  const held = Promise.withResolvers();
  const app = open({ signIn: [held.promise] });
  const first = app.start("jira");
  expect(await app.start("jira")).toBeNull();

  held.resolve(choose);
  await first;
  expect(await app.start("jira")).toBeNull();
  expect(app.state.value).toBe("choosing");
  expect(app.ops()).toEqual(["signIn"]);
});

it("asks for the site only when told to", async () => {
  const app = open({ signIn: [finish], signInFinish: [choose, connected] });
  expect(await app.choose("b")).toBeNull();
  expect(app.calls).toEqual([]);

  expect(await app.start("jira")).toBeNull();
  expect([app.state.value, app.sites.value]).toEqual(["choosing", sites]);

  expect(await app.choose("b")).toEqual({ warning: null });
  expect(app.calls.at(-1)).toEqual(["signInFinish", { cloudId: "b" }]);
  expect([app.state.value, app.sites.value]).toEqual(["idle", []]);
});
