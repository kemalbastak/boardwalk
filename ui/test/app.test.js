import { flushPromises } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import { openApp } from "./host.js";

const field = (id, label, type) => ({ id, label, type, placeholder: "" });
const jira = {
  id: "jira", name: "Jira", connected: true, help: "Create a token.",
  fields: [field("site", "Jira address", "text"), field("email", "Email", "email"), field("token", "API token", "password")],
};
const linear = { id: "linear", name: "Linear", connected: false, help: "Create a key.", fields: [field("token", "API key", "password")] };
const init = {
  trackers: [jira, linear],
  board: { tracker: "jira", id: "1", name: "Boardwalk" },
  me: { id: "u1", name: "Test User" },
  rejected: false,
  panel: false,
};
const noBoard = { ...init, board: null };
const signedOut = { ...noBoard, trackers: [{ ...jira, connected: false }, linear] };
const card = (key, summary, more = {}) => ({
  key, summary, type: "Task", priority: "Medium", statusId: "1", status: "To Do", category: "new",
  assignee: null, assigneeId: null, parent: null, labels: [], updated: "2026-12-31T10:00:00.000+0000", ...more,
});
const load = {
  columns: [{ name: "To Do", statuses: ["1"] }],
  issues: [card("BW-1", "Write the first test")],
  sprint: "Sprint 1",
  usesSprints: true,
  truncated: false,
  current: "",
};
const boards = [{ id: "1", name: "Boardwalk", project: "BW" }, { id: "2", name: "Second board", project: "SB" }];
const offline = new Error("Couldn't reach Jira: offline");

const named = (wrapper, name) => wrapper.findAll("button").find((b) => b.text() === name || b.attributes("aria-label") === name);
const click = async (wrapper, name) => {
  const button = named(wrapper, name);
  button.element.focus();
  await button.trigger("click");
  await flushPromises();
};
const enter = (input, isComposing = false) => {
  input.element.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing, bubbles: true }));
  return flushPromises();
};
const alert = (wrapper) => wrapper.find("[role=alert]");
const pickApp = async (wrapper, name) => {
  await wrapper.findAll("[aria-label='Task app'] button").find((b) => b.text().startsWith(name)).trigger("click");
  await flushPromises();
};

it("shows the board it gets from the plugin", async () => {
  const { wrapper, sent } = await openApp({ init, load });

  expect(wrapper.text()).toContain("Write the first test");
  expect(sent("init")).toHaveLength(1);
  expect(sent("load")).toHaveLength(1);
});

it("a failed start of the plugin can be retried", async () => {
  const replies = { init: new Error("The plugin stopped."), load };
  const { wrapper } = await openApp(replies);

  expect(alert(wrapper).text()).toBe("The plugin stopped.");
  expect(wrapper.text()).not.toContain("Choose a board");
  expect(named(wrapper, "Change board")).toBeUndefined();

  const held = Promise.withResolvers();
  replies.init = () => held.promise;
  await click(wrapper, "Retry");
  expect(wrapper.text()).toContain("Loading…");
  expect(alert(wrapper).exists()).toBe(false);
  expect(named(wrapper, "Retry").element.disabled).toBe(true);

  held.resolve(init);
  await flushPromises();
  expect(wrapper.text()).toContain("Write the first test");
  expect(wrapper.element.contains(document.activeElement)).toBe(true);
});

it("a failed first load never says the board is empty", async () => {
  const replies = { init, load: offline, boards };
  const { wrapper } = await openApp(replies);

  expect(alert(wrapper).text()).toBe(offline.message);
  expect(wrapper.text()).not.toContain("no active sprint");
  expect(wrapper.text()).not.toContain("There are no cards");

  await click(wrapper, "Change board");
  expect(wrapper.text()).toContain("Second board");

  await click(wrapper, "Back to Boardwalk");
  expect(alert(wrapper).text()).toBe(offline.message);
  replies.load = load;
  await click(wrapper, "Retry");
  expect(wrapper.text()).toContain("Write the first test");
});

it("a failed refresh keeps the cards", async () => {
  const replies = { init, load };
  const { wrapper } = await openApp(replies);

  replies.load = offline;
  await click(wrapper, "Refresh");
  expect(alert(wrapper).text()).toContain(offline.message);
  expect(wrapper.text()).toContain("Write the first test");

  replies.load = load;
  await click(wrapper, "Retry");
  expect(alert(wrapper).exists()).toBe(false);
  expect(wrapper.element.contains(document.activeElement)).toBe(true);
});

it("only a failed load offers a retry on the board", async () => {
  const { wrapper } = await openApp({ init, load, issue: offline });

  await click(wrapper, "Refresh");
  await wrapper.find("#card-BW-1").trigger("click");
  await flushPromises();

  expect(alert(wrapper).text()).toContain(offline.message);
  expect(named(wrapper, "Dismiss")).toBeDefined();
  expect(named(wrapper, "Retry")).toBeUndefined();
});

it("true empty boards say so", async () => {
  const held = Promise.withResolvers();
  const replies = { init, load: () => held.promise };
  const { wrapper } = await openApp(replies);
  expect(wrapper.find("main").text()).toBe("Loading…");

  held.resolve({ ...load, issues: [], sprint: "" });
  await flushPromises();
  expect(wrapper.find("main").text()).toBe("This board has no active sprint.");

  replies.load = { ...load, issues: [] };
  await click(wrapper, "Refresh");
  expect(wrapper.find("main").text()).toBe("There are no cards on this board.");
});

it("a failed board search is not an empty result", async () => {
  const replies = { init: noBoard, boards: offline };
  const { wrapper } = await openApp(replies);
  expect(alert(wrapper).text()).toBe(offline.message);
  expect(wrapper.text()).not.toContain("No boards found.");

  replies.boards = [];
  await click(wrapper, "Search");
  expect(alert(wrapper).exists()).toBe(false);
  expect(wrapper.text()).toContain("No boards found.");

  replies.boards = () => new Promise(() => {});
  await click(wrapper, "Search");
  expect(alert(wrapper).exists()).toBe(false);
  expect(wrapper.text()).not.toContain("No boards found.");
});

it("a refused login opens the form", async () => {
  const replies = { init: { ...init, rejected: true, problem: "Jira refused the login." }, connect: null, boards };
  const { wrapper, sent } = await openApp(replies);

  expect(alert(wrapper).text()).toBe("Jira refused the login.");
  expect(wrapper.find("[aria-label='Connect Jira']").exists()).toBe(true);
  expect(named(wrapper, "Disconnect Jira")).toBeUndefined();
  expect(sent("boards")).toHaveLength(0);

  await click(wrapper, "Connect Jira");
  expect(wrapper.text()).toContain("Second board");
  expect(wrapper.find("[aria-label='Connect Jira']").exists()).toBe(false);
});

it("another problem keeps the board reachable", async () => {
  const replies = { init: { ...init, problem: offline.message }, load };
  const { wrapper } = await openApp(replies);

  expect(alert(wrapper).text()).toBe(offline.message);
  expect(wrapper.find("input").exists()).toBe(false);

  replies.init = init;
  await click(wrapper, "Retry");
  expect(wrapper.text()).toContain("Write the first test");
});

it("sign in again can be cancelled", async () => {
  const { wrapper } = await openApp({ init: noBoard, boards });
  const form = () => wrapper.find("[aria-label='Connect Jira']");

  await click(wrapper, "Sign in again");
  expect(form().exists()).toBe(true);
  expect(named(wrapper, "Disconnect Jira")).toBeUndefined();
  expect(document.activeElement).toBe(wrapper.find("#site").element);
  await wrapper.find("#token").setValue("typed");

  await click(wrapper, "Cancel");
  expect(form().exists()).toBe(false);
  expect(wrapper.text()).toContain("Second board");
  expect(wrapper.element.contains(document.activeElement)).toBe(true);

  await click(wrapper, "Sign in again");
  expect(wrapper.find("#token").element.value).toBe("");
  await pickApp(wrapper, "Linear");
  await pickApp(wrapper, "Jira");
  expect(form().exists()).toBe(false);
});

describe.each([
  ["connect", "connect", "Connect Jira", "#email", "test@example.com", { init: signedOut }, { tracker: "jira", site: "example.atlassian.net", email: "test@example.com", token: "typed" }],
  ["board search", "boards", "Search", "#board-query", "second", { init: noBoard, boards }, { tracker: "jira", query: "second" }],
])("%s runs once per action", (_, op, name, selector, value, start, args) => {
  const ready = async () => {
    const replies = { ...start };
    const app = await openApp(replies);
    for (const [id, text] of [["#site", args.site], ["#token", args.token], [selector, value]]) if (text) await app.wrapper.find(id).setValue(text);
    const held = Promise.withResolvers();
    replies[op] = () => held.promise;
    const before = app.sent(op).length;
    return { ...app, held, input: app.wrapper.find(selector), made: () => app.sent(op).slice(before) };
  };

  it("on a click, whatever follows while the reply is held", async () => {
    const { wrapper, input, held, made } = await ready();
    const button = named(wrapper, name);
    await button.trigger("click");
    await button.trigger("click");
    await enter(input);
    expect(made()).toEqual([args]);

    held.resolve(offline);
    await flushPromises();
    expect(alert(wrapper).text()).toBe(offline.message);
    expect(wrapper.find(selector).element.value).toBe(value);
  });

  it("on Enter, but not while text is being composed", async () => {
    const { input, made } = await ready();
    await enter(input, true);
    expect(made()).toEqual([]);
    await enter(input);
    expect(made()).toEqual([args]);
  });
});

it("a refused new login leaves the old one and empties the password", async () => {
  const { wrapper } = await openApp({ init: noBoard, boards, connect: new Error("Jira refused the login.") });
  await click(wrapper, "Sign in again");
  await wrapper.find("#token").setValue("typed");
  await click(wrapper, "Connect Jira");

  expect(alert(wrapper).text()).toBe("Jira refused the login.");
  expect(wrapper.find("#token").element.value).toBe("");
  await click(wrapper, "Cancel");
  expect(named(wrapper, "Disconnect Jira")).toBeDefined();
});

describe("a reply that arrives after another app was picked", () => {
  const both = { ...noBoard, trackers: [jira, { ...linear, connected: true }] };
  const state = (wrapper, name) => wrapper.findAll("[aria-label='Task app'] button").find((b) => b.text().startsWith(name)).find("small").text();

  it("connects the app it was sent for", async () => {
    const held = Promise.withResolvers();
    const { wrapper, sent } = await openApp({ init: signedOut, connect: () => held.promise });
    await click(wrapper, "Connect Jira");
    await pickApp(wrapper, "Linear");
    held.resolve(null);
    await flushPromises();

    expect([state(wrapper, "Jira"), state(wrapper, "Linear")]).toEqual(["Connected", "Set up"]);
    expect(wrapper.find("[aria-label='Connect Linear']").exists()).toBe(true);
    expect(sent("boards")).toEqual([]);
  });

  it("disconnects the app it was sent for", async () => {
    const held = Promise.withResolvers();
    const { wrapper } = await openApp({ init: both, boards, disconnect: () => held.promise });
    await click(wrapper, "Disconnect Jira");
    await pickApp(wrapper, "Linear");
    held.resolve(null);
    await flushPromises();

    expect([state(wrapper, "Jira"), state(wrapper, "Linear")]).toEqual(["Set up", "Connected"]);
    expect(wrapper.text()).toContain("Second board");
  });

  it("never lists the other app's boards", async () => {
    const held = Promise.withResolvers();
    const { wrapper } = await openApp({ init: both, boards: ({ tracker }) => (tracker === "jira" ? held.promise : new Promise(() => {})) });
    await pickApp(wrapper, "Linear");
    held.resolve(boards);
    await flushPromises();

    expect(wrapper.text()).not.toContain("Second board");
  });
});

it("each app has its own form", async () => {
  const { wrapper } = await openApp({ init: signedOut });
  const inputs = () => wrapper.findAll(".fields label").map((l) => [l.text(), l.find("input").attributes("type")]);

  expect(inputs()).toEqual([["Jira address", "text"], ["Email", "email"], ["API token", "password"]]);
  await pickApp(wrapper, "Linear");
  expect(inputs()).toEqual([["API key", "password"]]);
});

it("another board starts empty", async () => {
  const replies = { init, load, boards, selectBoard: null };
  const { wrapper } = await openApp(replies);

  await click(wrapper, "Change board");
  replies.init = { ...init, board: { tracker: "jira", id: "2", name: "Second board" } };
  replies.load = offline;
  await wrapper.findAll("button").find((b) => b.text().startsWith("Second board")).trigger("click");
  await flushPromises();

  expect(alert(wrapper).text()).toBe(offline.message);
  expect(named(wrapper, "Retry")).toBeDefined();
  expect(wrapper.text()).not.toContain("Write the first test");
});

it("only https links in card text are links", async () => {
  const description = "[safe](https://example.com/a) [plain](http://example.com/b) [script](javascript:void)";
  const { wrapper } = await openApp({
    init, load,
    issue: {
      issue: { ...card("BW-1", "Write the first test"), description, acceptance: "", comments: [] },
      start: { branch: "BW-1", base: "origin/main", branchNote: "", agentBranch: false, current: "main", gitError: null, prompt: "Work", provider: "claude" },
    },
  });
  await wrapper.find("#card-BW-1").trigger("click");
  await flushPromises();

  expect(wrapper.findAll(".md a").map((a) => a.attributes("href"))).toEqual(["https://example.com/a"]);
  expect(wrapper.find(".md").text()).toContain("[plain](http://example.com/b)");
});

it("search and avatars narrow 1000 cards", async () => {
  const people = [["u1", "Test User"], ["u2", "Other User"], [null, null]];
  const issues = Array.from({ length: 1000 }, (_, i) =>
    card(`BW-${i + 1}`, i % 10 ? "Routine work" : "Rare work", { statusId: String((i % 4) + 1), assigneeId: people[i % 3][0], assignee: people[i % 3][1] }));
  const columns = ["To Do", "Doing", "Review", "Done"].map((name, i) => ({ name, statuses: [String(i + 1)] }));
  const { wrapper } = await openApp({ init, load: { ...load, columns, issues } });
  const shown = () => wrapper.findAll("section .card").length;
  expect(shown()).toBe(1000);

  await wrapper.find("#search").setValue("rare");
  expect(shown()).toBe(100);
  await click(wrapper, "Show Other User");
  expect(shown()).toBe(33);
  await click(wrapper, "Clear filters");
  expect(shown()).toBe(1000);
});

it.each([
  ["ABC-12-x", ["ABC-12"]],
  ["feature/ABC-1-y", ["ABC-1"]],
  ["", []],
])("the badge marks the checked-out card only: %s", async (current, keys) => {
  const issues = [card("ABC-1", "One"), card("ABC-12", "Twelve")];
  const { wrapper } = await openApp({ init, load: { ...load, issues, current } });

  const marked = wrapper.findAll(".card").filter((c) => c.text().includes("On this branch"));
  expect(marked.map((c) => c.find("b").text())).toEqual(keys);
});
