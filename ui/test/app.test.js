import { flushPromises } from "@vue/test-utils";
import { describe, expect, it, onTestFinished, vi } from "vitest";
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

it("sample data is not called a prototype", async () => {
  const { wrapper } = await openApp({ init: signedOut });
  await click(wrapper, "Try with sample data");

  expect(wrapper.find(".demo").text()).toContain("Sample data. Not connected to a task app, Git or an agent.");
  expect(wrapper.text()).not.toMatch(/prototype/i);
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
      start: { branch: "BW-1", base: "origin/main", branchNote: "", agentBranch: false, current: "main", gitError: null, prompt: "Work", agent: "Claude Code" },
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

const statuses = {
  1: { statusId: "1", status: "To Do", category: "new" },
  2: { statusId: "2", status: "In Progress", category: "indeterminate" },
  3: { statusId: "3", status: "Done", category: "done" },
};
const threeColumns = {
  ...load,
  columns: Object.values(statuses).map((s) => ({ name: s.status, statuses: [s.statusId] })),
  issues: [card("APP-1", "First card"), card("APP-2", "Second card")],
  current: "main",
};
const branchNote = "Create the branch by my rule.\n\n";
const details = (issue = {}, start = {}) => ({
  issue: { ...card("APP-1", "First card"), description: "", acceptance: "", comments: [], ...issue },
  start: { branch: "APP-1-first-card", base: "origin/main", branchNote, agentBranch: false, current: "main", gitError: null, prompt: "Work on APP-1.", agent: "Claude Code", terminal: false, opens: null, ...start },
});
const started = {
  steps: [{ name: "branch", state: "done", text: "Created it." }, { name: "status", state: "done", text: "Moved it." }, { name: "agent", state: "done", text: "Task is ready." }],
  moved: statuses[2],
  current: "APP-1-first-card",
};
const startButton = "Start with Claude Code";
const openCard = async (wrapper, key = "APP-1") => {
  await wrapper.find(`#card-${key}`).trigger("click");
  await flushPromises();
};
const labelled = (wrapper, label) => {
  const found = wrapper.findAll("label").find((l) => l.text().startsWith(label));
  return found?.find("input, textarea");
};
const columnOf = (wrapper, key) => wrapper.findAll("section").find((s) => s.find(`#card-${key}`).exists())?.attributes("aria-label");
const shownStatus = (select) => select.element.selectedOptions[0].text;
const pointer = (type, more) => new PointerEvent(type, { bubbles: true, pointerId: 1, buttons: type === "pointerup" ? 0 : 1, ...more });
const carry = (wrapper, key, column, x = 40) => {
  const from = wrapper.find(`#card-${key}`).element;
  const target = wrapper.find(`section[aria-label="${column}"]`).element;
  document.elementFromPoint = () => target;
  from.setPointerCapture = () => {};
  from.dispatchEvent(pointer("pointerdown"));
  from.dispatchEvent(pointer("pointermove", { clientX: x }));
  return () => from.dispatchEvent(pointer("pointerup", { clientX: x }));
};
const drop = async (wrapper, key, column) => {
  carry(wrapper, key, column)();
  await flushPromises();
};
const fakeTime = () => {
  // flushPromises needs the real setImmediate.
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
  onTestFinished(() => vi.useRealTimers());
};
const secondBoard = { ...init, board: { tracker: "jira", id: "2", name: "Second board" } };
const sentPrompts = (sent) => sent("start").map((args) => args.prompt);

it("start sends what is on screen", async () => {
  const { wrapper, sent } = await openApp({ init, load: threeColumns, issue: details(), start: started });
  await openCard(wrapper);
  await labelled(wrapper, "Branch").setValue("my-branch");
  await labelled(wrapper, "Start from").setValue("develop");
  await labelled(wrapper, "Prompt").setValue("My own words.");
  await click(wrapper, startButton);

  expect(sent("start")).toEqual([{ key: "APP-1", branch: "my-branch", base: "develop", agentBranch: false, prompt: "My own words.", carry: false, terminal: false }]);
  expect(wrapper.findAll(".steps li").map((s) => s.text())).toEqual(["Created it.", "Moved it.", "Task is ready."]);
});

it.each([
  ["Gemini CLI", "Gemini CLI", "Gemini CLI"],
  ["", "the agent", "The agent"],
])("the agent's name comes from the plugin: %j", async (agent, name, atStart) => {
  const { wrapper } = await openApp({ init, load: threeColumns, issue: details({}, { agent }) });
  await openCard(wrapper);
  expect(named(wrapper, `Start with ${name}`)).toBeDefined();
  expect(labelled(wrapper, `Prompt for ${name}`)).toBeDefined();

  await click(wrapper, "Use my branch rule");
  expect(wrapper.text()).toContain(`${atStart} names and creates the branch`);
});

describe("a login refused while the board is open", () => {
  const refusal = "Jira rejected the sign-in. Check your credentials.";
  const refused = { ...init, me: null, rejected: true, problem: refusal };
  const form = (wrapper) => wrapper.find("[aria-label='Connect Jira']");

  it.each([
    ["load", (wrapper) => click(wrapper, "Refresh")],
    ["issue", (wrapper) => openCard(wrapper, "APP-2")],
    ["move", (wrapper) => drop(wrapper, "APP-2", "Done")],
    ["start", (wrapper) => click(wrapper, startButton)],
    ["open", (wrapper) => click(wrapper, "Open in Jira")],
  ])("opens the form and keeps the board: %s", async (op, act) => {
    const replies = { init, load: threeColumns, issue: details(), connect: null, boards };
    const { wrapper, sent } = await openApp(replies);
    await openCard(wrapper);

    Object.assign(replies, { init: refused, [op]: new Error(refusal) });
    await act(wrapper);
    expect(alert(wrapper).text()).toBe(refusal);
    expect(form(wrapper).exists()).toBe(true);
    expect(document.activeElement).toBe(wrapper.find("#site").element);

    Object.assign(replies, { init, load: threeColumns });
    await click(wrapper, "Connect Jira");
    await click(wrapper, "Back to Boardwalk");
    expect(columnOf(wrapper, "APP-1")).toBe("To Do");
    expect([sent("disconnect"), sent("selectBoard")]).toEqual([[], []]);
  });

  it("doesn't take the user out of the board picker", async () => {
    const held = Promise.withResolvers();
    const replies = { init, load: threeColumns, boards };
    const { wrapper } = await openApp(replies);
    Object.assign(replies, { init: () => held.promise, load: new Error(refusal) });
    await click(wrapper, "Refresh");
    await click(wrapper, "Change board");
    held.resolve(refused);
    await flushPromises();

    expect(form(wrapper).exists()).toBe(false);
    expect(wrapper.text()).toContain("Second board");
  });
});

it.each([
  ["origin/main", "origin/main"],
  ["", "No main branch found, enter one"],
])("an empty starting point names the main branch: %s", async (main, placeholder) => {
  const { wrapper } = await openApp({ init, load: threeColumns, issue: details({}, { base: main }) });
  await openCard(wrapper);
  const base = labelled(wrapper, "Start from");
  expect(base.element.value).toBe(main);

  await base.setValue("");
  expect(base.attributes("placeholder")).toBe(placeholder);
});

const before = (first, second) => Boolean(first.element.compareDocumentPosition(second.element) & Node.DOCUMENT_POSITION_FOLLOWING);
const agentHint = "Boardwalk created an agent task from this card. It can't see whether you sent or deleted the task.";
const terminalHint = "Claude Code was started in a terminal from this card. The button shows it while it is still running in this window.";
const notice = "Claude Code starts working in a terminal as soon as you click. There is no review step, so check the prompt first.";

it("a card that was never started looks as before", async () => {
  const issue = details({}, { terminal: undefined, opens: undefined });
  const { wrapper, sent } = await openApp({ init, load: threeColumns, issue, start: offline });
  await openCard(wrapper);
  const area = wrapper.find(".flow");

  expect(area.findAll("button").map((b) => b.text())).toEqual(["Name it here", "Use my branch rule", startButton]);
  expect(area.findAll("p").map((p) => p.text())).toEqual(["Now on main"]);
  await click(wrapper, startButton);
  expect(sent("start").map((args) => args.terminal)).toEqual([false]);
});

it.each([
  ["agent", "Open agent task", agentHint],
  ["terminal", "Open terminal", terminalHint],
])("a started card opens its task: %s", async (opens, name, hint) => {
  const held = Promise.withResolvers();
  const replies = { init, load: threeColumns, issue: details({}, { opens }), openTask: () => held.promise, start: () => new Promise(() => {}) };
  const { wrapper, sent } = await openApp(replies);
  await openCard(wrapper);
  expect(wrapper.find(".flow").text()).toContain(hint);

  await click(wrapper, name);
  await click(wrapper, name);
  expect(sent("openTask")).toEqual([{ key: "APP-1" }]);

  held.resolve(null);
  await flushPromises();
  expect(named(wrapper, name).element.disabled).toBe(false);
  await click(wrapper, "Start again with Claude Code");
  expect(named(wrapper, name).element.disabled).toBe(true);
});

it("copies the card's link and says so", async () => {
  const url = "https://acme.atlassian.net/browse/APP-1";
  const replies = { init, load: threeColumns, issue: details({ url }), copyLink: null };
  const { wrapper, sent } = await openApp(replies);
  await openCard(wrapper);
  fakeTime();
  await click(wrapper, "Copy link");
  expect(sent("copyLink")).toEqual([{ url }]);
  expect(named(wrapper, "Link copied")).toBeTruthy();
  vi.advanceTimersByTime(2000);
  await flushPromises();

  replies.copyLink = new Error("Boardwalk isn't allowed to copy.");
  await click(wrapper, "Copy link");
  expect(alert(wrapper).text()).toContain("Boardwalk isn't allowed to copy.");
  expect(named(wrapper, "Link copied")).toBeUndefined();
});

it("a task that can't be opened says why", async () => {
  const refusal = "Boardwalk isn't allowed to open the task. Allow ide.commands under Settings > Plugins > Boardwalk > Permissions, or open the task in the Agents window.";
  const { wrapper } = await openApp({ init, load: threeColumns, issue: details({}, { opens: "agent" }), openTask: new Error(refusal) });
  await openCard(wrapper);
  await click(wrapper, "Open agent task");

  expect(alert(wrapper).text()).toContain(refusal);
  expect(named(wrapper, "Start again with Claude Code").element.disabled).toBe(false);
});

it.each([
  ["a created task", "agent", "Start again with Claude Code"],
  ["a failed agent step", null, startButton],
])("start again brings the form back with the edits: %s", async (_, opens, again) => {
  const { wrapper } = await openApp({ init, load: threeColumns, issue: details(), start: { ...started, opens } });
  await openCard(wrapper);
  await labelled(wrapper, "Branch").setValue("my-branch");
  await labelled(wrapper, "Prompt").setValue("My own words.");
  await click(wrapper, startButton);
  expect(wrapper.findAll(".steps li")).toHaveLength(3);
  expect(Boolean(named(wrapper, "Open agent task"))).toBe(opens === "agent");

  await click(wrapper, "Start again");
  expect(wrapper.find(".steps").exists()).toBe(false);
  expect(["Branch", "Prompt"].map((label) => labelled(wrapper, label).element.value)).toEqual(["my-branch", "My own words."]);
  expect(document.activeElement).toBe(wrapper.find("#prompt").element);
  expect(named(wrapper, again)).toBeDefined();
  expect(named(wrapper, "Start again")).toBeUndefined();
});

it("a start in the terminal is announced", async () => {
  const refusal = "The prompt is 5000 bytes, and a start in the terminal takes at most 4096. Shorten it, or set “Start in” to Agents window.";
  const replies = { init, load: threeColumns, issue: details({}, { terminal: true }), start: { needsCarry: 2, current: "main" } };
  const { wrapper, sent } = await openApp(replies);
  await openCard(wrapper);
  await labelled(wrapper, "Prompt").setValue("My own words.");
  const announced = (button) => {
    const text = wrapper.findAll(".flow p").find((p) => p.text() === notice);
    return Boolean(text) && before(text, named(wrapper, button));
  };
  expect(announced(startButton)).toBe(true);

  await click(wrapper, startButton);
  expect(announced("Move and start")).toBe(true);

  replies.start = new Error(refusal);
  await click(wrapper, "Move and start");
  expect(sent("start").map((args) => args.terminal)).toEqual([true, true]);
  expect(alert(wrapper).text()).toContain(refusal);
  expect(labelled(wrapper, "Prompt").element.value).toBe("My own words.");
  expect(announced(startButton)).toBe(true);
});

describe("the other surface's start brings the button", () => {
  const event = (key) => ({ op: "start", key, moved: null, current: "main", opens: "agent" });

  it("on the open card only", async () => {
    const { wrapper, push } = await openApp({ init, load: threeColumns, issue: details() });
    await openCard(wrapper);
    await push(event("APP-2"));
    expect(named(wrapper, "Open agent task")).toBeUndefined();

    await push(event("APP-1"));
    expect(named(wrapper, "Open agent task")).toBeDefined();
  });

  it("without disturbing a card that still loads", async () => {
    const held = Promise.withResolvers();
    const { wrapper, push } = await openApp({ init, load: threeColumns, issue: () => held.promise });
    await openCard(wrapper);
    await push(event("APP-1"));
    held.resolve(details({}, { opens: "agent" }));
    await flushPromises();

    expect(alert(wrapper).exists()).toBe(false);
    expect(named(wrapper, "Open agent task")).toBeDefined();
  });
});

it("an own start beats an earlier one elsewhere", async () => {
  const held = Promise.withResolvers();
  const { wrapper, push } = await openApp({ init, load: threeColumns, issue: details({}, { terminal: true }), start: () => held.promise });
  await openCard(wrapper);
  await click(wrapper, startButton);
  await push({ op: "start", key: "APP-1", moved: null, current: "main", opens: "agent" });
  held.resolve({ ...started, opens: "terminal" });
  await flushPromises();

  expect(named(wrapper, "Open terminal")).toBeDefined();
  expect(named(wrapper, "Open agent task")).toBeUndefined();
});

it.each([
  ["the prompt edited", "My own words.", "My own words."],
  ["only the branch edited", null, "Work on APP-1."],
])("prompt edits stay with their mode: %s", async (_, words, kept) => {
  const replies = { init, load: threeColumns, issue: details(), start: offline };
  const { wrapper, sent } = await openApp(replies);
  const shown = () => ["Branch", "Prompt"].map((label) => labelled(wrapper, label).element.value);
  const reopen = async (terminal) => {
    await click(wrapper, "Close");
    replies.issue = details({}, terminal ? { terminal, prompt: "Built for the terminal." } : {});
    await openCard(wrapper);
  };
  await openCard(wrapper);
  await labelled(wrapper, "Branch").setValue("my-branch");
  if (words) await labelled(wrapper, "Prompt").setValue(words);

  await reopen(true);
  expect(shown()).toEqual(["my-branch", "Built for the terminal."]);
  await click(wrapper, startButton);
  expect(sentPrompts(sent)).toEqual(["Built for the terminal."]);

  await labelled(wrapper, "Prompt").setValue("Terminal words.");
  await click(wrapper, "Reset to template");
  expect(shown()).toEqual(["my-branch", "Built for the terminal."]);

  await reopen(false);
  expect(shown()).toEqual(["my-branch", kept]);
});

it("the branch note is sent once, only with the rule", async () => {
  const { wrapper, sent } = await openApp({ init, load: threeColumns, issue: details({}, { agentBranch: true }), start: new Error("Not now.") });
  await openCard(wrapper);
  await click(wrapper, startButton);

  await labelled(wrapper, "Prompt").setValue("My own words.");
  await labelled(wrapper, "Branch instructions").setValue("  Ask me for a name.\n");
  await click(wrapper, "Name it here");
  expect(labelled(wrapper, "Branch instructions")).toBeUndefined();
  await click(wrapper, startButton);

  await click(wrapper, "Use my branch rule");
  await click(wrapper, startButton);

  await labelled(wrapper, "Branch instructions").setValue(" \n");
  await click(wrapper, startButton);

  expect(sentPrompts(sent)).toEqual([
    "Create the branch by my rule.\n\nWork on APP-1.",
    "My own words.",
    "Ask me for a name.\n\nMy own words.",
    "My own words.",
  ]);
});

it("a changed template reaches a card whose prompt wasn't edited", async () => {
  const replies = { init, load: threeColumns, issue: details({}, { agentBranch: false }) };
  const { wrapper } = await openApp(replies);
  const field = (label) => labelled(wrapper, label).element.value;
  const reopen = async (prompt) => {
    await click(wrapper, "Close");
    replies.issue = details({}, { agentBranch: false, prompt });
    await openCard(wrapper);
  };
  await openCard(wrapper);
  await labelled(wrapper, "Branch").setValue("my-branch");
  await click(wrapper, "Use my branch rule");

  await reopen("My new template.");
  expect(field("Prompt")).toBe("My new template.");
  expect(named(wrapper, "Reset to template")).toBeUndefined();
  await click(wrapper, "Name it here");
  expect(field("Branch")).toBe("my-branch");

  await labelled(wrapper, "Prompt").setValue("My words");
  await reopen("A newer template.");
  expect(field("Prompt")).toBe("My words");
  await click(wrapper, "Reset to template");
  await reopen("The newest template.");
  expect(field("Prompt")).toBe("The newest template.");
});

it("drafts and reset cover both fields", async () => {
  const { wrapper } = await openApp({ init, load: threeColumns, issue: details({}, { agentBranch: true }) });
  const fields = () => ["Branch instructions", "Prompt"].map((label) => labelled(wrapper, label).element.value);
  await openCard(wrapper);
  expect(named(wrapper, "Reset to template")).toBeUndefined();
  await labelled(wrapper, "Branch instructions").setValue("My note");
  expect(named(wrapper, "Reset to template")).toBeDefined();
  await labelled(wrapper, "Prompt").setValue("My words");

  await click(wrapper, "Close");
  await openCard(wrapper);
  expect(fields()).toEqual(["My note", "My words"]);

  await click(wrapper, "Reset to template");
  expect(fields()).toEqual(["Create the branch by my rule.", "Work on APP-1."]);
  expect(named(wrapper, "Reset to template")).toBeUndefined();
});

const unused = (lines, more = 0) => ({ hint: "Not all of your placeholders are used.", lines, more });
const twoLines = ["Row 2, {team name}: a name has no spaces.", "Row 4, {key}: Boardwalk fills this one itself."];
const listed = (wrapper) => wrapper.findAll("#unused li").map((line) => line.text());

it.each([["null", { unused: null }], ["absent", {}]])("no unused placeholders, no list: %s", async (_, start) => {
  const { wrapper } = await openApp({ init, load: threeColumns, issue: details({}, start) });
  await openCard(wrapper);
  expect(wrapper.find("#unused").exists()).toBe(false);
  expect(labelled(wrapper, "Prompt").attributes()).not.toHaveProperty("aria-describedby");
});

it.each([["tab", false], ["panel", true]])("unused placeholders are listed before the start: %s", async (_, panel) => {
  const issue = details({}, { unused: unused(twoLines) });
  const { wrapper, sent } = await openApp({ init: { ...init, panel }, load: threeColumns, issue, start: started });
  await openCard(wrapper);
  const list = wrapper.find("#unused");
  const prompt = labelled(wrapper, "Prompt");

  expect(list.attributes("role")).toBe("note");
  expect(list.findAll("p").map((p) => p.text())).toEqual(["Not all of your placeholders are used."]);
  expect(listed(wrapper)).toEqual(twoLines);
  expect(before(prompt, list)).toBe(true);
  expect(before(list, named(wrapper, startButton))).toBe(true);
  expect(prompt.attributes("aria-describedby")).toBe("unused");

  expect(named(wrapper, startButton).element.disabled).toBe(false);
  await click(wrapper, startButton);
  expect(sentPrompts(sent)).toEqual(["Work on APP-1."]);
});

it("the list counts what it leaves out", async () => {
  const five = [1, 2, 3, 4, 5].map((row) => `Row ${row}: the name is missing.`);
  const { wrapper } = await openApp({ init, load: threeColumns, issue: details({}, { unused: unused(five, 3) }) });
  await openCard(wrapper);
  expect(listed(wrapper)).toEqual(five);
  expect(wrapper.findAll("#unused p").at(-1)?.text()).toBe("And 3 more.");
});

it("a listed name is plain text", async () => {
  const line = "Row 1, {<b>x</b>}: a name has no such characters.";
  const { wrapper } = await openApp({ init, load: threeColumns, issue: details({}, { unused: unused([line]) }) });
  await openCard(wrapper);
  expect(listed(wrapper)).toEqual([line]);
  expect(wrapper.find("#unused b").exists()).toBe(false);
});

it("the list stays after an edit and a reset", async () => {
  const { wrapper } = await openApp({ init, load: threeColumns, issue: details({}, { unused: unused(twoLines) }) });
  await openCard(wrapper);
  await labelled(wrapper, "Prompt").setValue("My own words.");
  expect(listed(wrapper)).toEqual(twoLines);

  await click(wrapper, "Reset to template");
  expect(labelled(wrapper, "Prompt").element.value).toBe("Work on APP-1.");
  expect(listed(wrapper)).toEqual(twoLines);
});

describe("a failed step is reported after the user left the card", () => {
  const steps = [
    { name: "branch", state: "done", text: "Created it." },
    { name: "status", state: "fail", text: "The card didn't move." },
    { name: "agent", state: "fail", text: "Couldn't create the task." },
  ];

  it.each([
    ["another card is open", ({ wrapper }) => openCard(wrapper, "APP-2")],
    ["the panel is closed", ({ wrapper }) => click(wrapper, "Close")],
    ["the board picker is open", ({ wrapper }) => click(wrapper, "Change board")],
    ["the board changed elsewhere", ({ push }) => push({ op: "selectBoard" })],
  ])("%s", async (_, leave) => {
    const held = Promise.withResolvers();
    const app = await openApp({ init, load: threeColumns, issue: ({ key }) => details({ key }), boards, start: () => held.promise });
    await openCard(app.wrapper);
    await click(app.wrapper, startButton);
    await leave(app);
    held.resolve({ steps, moved: null, current: "APP-1-first-card" });
    await flushPromises();

    expect(alert(app.wrapper).text()).toContain("APP-1: The card didn't move. Couldn't create the task.");
    expect(app.wrapper.find(".steps").exists()).toBe(false);
  });
});

it("uncommitted files are asked about", async () => {
  const { wrapper, sent } = await openApp({
    init, load: threeColumns, issue: details(),
    start: ({ carry }) => (carry ? started : { needsCarry: 2, current: "main" }),
  });
  await openCard(wrapper);
  await click(wrapper, startButton);
  expect(wrapper.find(".ask").text()).toContain("Uncommitted files on main: 2.");

  await click(wrapper, "Cancel");
  expect(wrapper.find(".ask").exists()).toBe(false);
  expect(sent("start")).toHaveLength(1);

  await click(wrapper, startButton);
  await click(wrapper, "Move and start");
  expect(sent("start").map((args) => args.carry)).toEqual([false, false, true]);
  expect(wrapper.findAll(".steps li")).toHaveLength(3);
});

it("a dropped card moves or goes back", async () => {
  const held = Promise.withResolvers();
  const replies = { init, load: threeColumns, move: () => held.promise };
  const { wrapper, sent } = await openApp(replies);
  await drop(wrapper, "APP-1", "In Progress");
  expect(columnOf(wrapper, "APP-1")).toBe("In Progress");
  held.resolve(statuses[2]);
  await flushPromises();
  expect(columnOf(wrapper, "APP-1")).toBe("In Progress");
  expect(sent("move")).toEqual([{ key: "APP-1", statuses: ["2"] }]);

  replies.move = new Error("The workflow doesn't allow it.");
  await drop(wrapper, "APP-1", "Done");
  expect(columnOf(wrapper, "APP-1")).toBe("In Progress");
  expect(alert(wrapper).text()).toContain("APP-1: The workflow doesn't allow it.");
});

it("a drag shows where the card goes and doesn't open it", async () => {
  const { wrapper, sent } = await openApp({ init, load: threeColumns, move: statuses[2], issue: new Error("opened") });
  const release = carry(wrapper, "APP-1", "In Progress");
  await flushPromises();
  expect(wrapper.find("section.over").attributes("aria-label")).toBe("In Progress");
  expect(wrapper.find(".ghost").text()).toContain("APP-1");

  release();
  await flushPromises();
  expect(wrapper.find(".ghost").exists() || wrapper.find("section.over").exists()).toBe(false);
  await wrapper.find("#card-APP-1").trigger("click", { detail: 1 });
  expect(sent("issue")).toEqual([]);

  await wrapper.find("#card-APP-1").trigger("click");
  expect(sent("issue")).toHaveLength(1);
});

it.each([
  ["a click with a shaky hand", 3, () => {}],
  ["Escape", 40, () => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }))],
  ["a cancelled pointer", 40, () => window.dispatchEvent(pointer("pointercancel"))],
  ["a release outside the board", 40, () => { document.elementFromPoint = () => null; }],
  ["a release the frame didn't see", 40, () => window.dispatchEvent(pointer("pointermove", { buttons: 0, clientX: 60 }))],
])("%s moves no card", async (_, x, end) => {
  const { wrapper, sent } = await openApp({ init, load: threeColumns, move: statuses[2] });
  const release = carry(wrapper, "APP-1", "In Progress", x);
  end();
  release();
  await flushPromises();
  expect(sent("move")).toEqual([]);
  expect(wrapper.find(".ghost").exists()).toBe(false);
});

const family = {
  ...load, columns: threeColumns.columns,
  issues: [
    card("APP-1", "Story", { parent: "Epic", parentKey: "APP-9" }),
    card("APP-2", "First part", { parent: "Story", parentKey: "APP-1", assignee: "Ada", assigneeId: "a" }),
    card("APP-3", "Second part", { parent: "Story", parentKey: "APP-1", ...statuses[3], assignee: "Test User", assigneeId: "u1" }),
    card("APP-4", "Same name", { parent: "Story", parentKey: "APP-8" }),
    card("APP-5", "Loose", {}),
  ],
};
const groupBy = async (wrapper, by) => {
  await wrapper.find("#group-by").setValue(by);
  await flushPromises();
};
const heads = (wrapper) => wrapper.findAll(".lane-head").map((h) => h.text().replace(/\s+/g, " "));

it("groups the board and the list", async () => {
  const { wrapper, sent } = await openApp({ init, load: family, groupBy: null });
  expect(heads(wrapper)).toEqual([]);
  await groupBy(wrapper, "parent");
  const parents = ["Epic0 of 1 doneAPP-9", "Story1 of 2 doneAPP-1", "Story0 of 1 doneAPP-8", "No parent0 of 1 done"];
  expect(heads(wrapper)).toEqual(parents);
  expect(columnOf(wrapper, "APP-3")).toBe("Story: Done");

  await click(wrapper, "List");
  expect(heads(wrapper)).toEqual(parents);
  await groupBy(wrapper, "assignee");
  expect(heads(wrapper).map((h) => h.replace(/\d.*/, ""))).toEqual([expect.stringContaining("Test User"), expect.stringContaining("Ada"), expect.stringContaining("Unassigned")]);
  expect(sent("groupBy")).toEqual([{ by: "parent" }, { by: "assignee" }]);
});

it("my subtasks stay in the group of a parent that isn't mine", async () => {
  const mine = { assignee: "Test User", assigneeId: "u1", parent: "Theirs", parentKey: "APP-1" };
  const issues = [card("APP-1", "Theirs", { assignee: "Ada", assigneeId: "a" }), card("APP-2", "My part", mine)];
  const { wrapper } = await openApp({ init: { ...init, group: "parent" }, load: { ...family, issues, subtasksProblem: "Jira returned error 500." } });
  await wrapper.find('[aria-label="Show Test User"]').trigger("click");
  expect(heads(wrapper)).toEqual(["Theirs0 of 1 doneAPP-1"]);
  expect(columnOf(wrapper, "APP-2")).toBe("Theirs: To Do");
  expect(wrapper.find(".notice").text()).toBe("Some subtasks may be missing: Jira returned error 500.");
});

it("a group folds, and a filter keeps its progress", async () => {
  const { wrapper } = await openApp({ init: { ...init, group: "parent" }, load: family });
  await wrapper.find("#search").setValue("second part");
  expect(heads(wrapper)).toEqual(["Story1 of 2 doneAPP-1"]);
  await wrapper.find(".lane-head button").trigger("click");
  expect(wrapper.find("#card-APP-3").exists()).toBe(false);
  expect(wrapper.find(".lane-head button").attributes("aria-expanded")).toBe("false");
});

it("a card changes its column only inside its own group", async () => {
  const { wrapper, sent } = await openApp({ init: { ...init, group: "assignee" }, load: family, move: statuses[3] });
  carry(wrapper, "APP-2", "Test User: Done");
  await flushPromises();
  expect(wrapper.find("section.over").exists()).toBe(false);
  await drop(wrapper, "APP-2", "Test User: Done");
  expect(sent("move")).toEqual([]);

  const release = carry(wrapper, "APP-2", "Ada: Done");
  await flushPromises();
  expect(wrapper.findAll("section.over").map((s) => s.attributes("aria-label"))).toEqual(["Ada: Done"]);
  release();
  await flushPromises();
  expect(sent("move")).toEqual([{ key: "APP-2", statuses: threeColumns.columns[2].statuses }]);
  expect(columnOf(wrapper, "APP-2")).toBe("Ada: Done");
});

it("shows subtasks from the task app and the board, and opens them", async () => {
  const away = card("APP-7", "Not on the board", statuses[3]);
  const issue = ({ key }) => {
    if (key === "APP-1") return details({ parent: "Epic", parentKey: "APP-9", subtasks: [card("APP-2", "Old title"), away] });
    return details({ ...away, parent: "Story", parentKey: "APP-1", statusId: "99", status: "Blocked", category: "new" });
  };
  const { wrapper, sent } = await openApp({ init, load: family, issue, move: statuses[3] });
  await openCard(wrapper);
  const shown = () => wrapper.findAll(".subtasks button").map((b) => b.attributes("aria-label"));
  expect(shown()).toEqual(["APP-2 First part, To Do", `APP-7 Not on the board, ${statuses[3].status}`, `APP-3 Second part, ${statuses[3].status}`]);
  expect(wrapper.find(".subtasks h2").text()).toBe("Subtasks 2 of 3 done");

  await wrapper.findAll(".subtasks button")[1].trigger("click");
  await flushPromises();
  expect(wrapper.find("aside h1").text()).toBe("Not on the board");
  expect(wrapper.find(".subtasks").exists()).toBe(false);
  const status = wrapper.find("#move-to");
  expect(shownStatus(status)).toBe("Blocked");
  await status.setValue("2");
  await flushPromises();
  expect(sent("move")).toEqual([{ key: "APP-7", statuses: threeColumns.columns[2].statuses }]);
  expect(shownStatus(wrapper.find("#move-to"))).toBe("Done");

  await wrapper.find("aside .up").trigger("click");
  await flushPromises();
  expect(sent("issue").map(({ key }) => key)).toEqual(["APP-1", "APP-7", "APP-1"]);
});

it("a refused move keeps what a reload brought meanwhile", async () => {
  const reload = Promise.withResolvers();
  const move = Promise.withResolvers();
  const replies = { init, load: threeColumns, move: () => move.promise };
  const { wrapper } = await openApp(replies);
  replies.load = () => reload.promise;
  await click(wrapper, "Refresh");
  await drop(wrapper, "APP-1", "In Progress");

  reload.resolve({ ...threeColumns, issues: [card("APP-1", "First card", statuses[3])] });
  await flushPromises();
  move.resolve(offline);
  await flushPromises();
  expect(columnOf(wrapper, "APP-1")).toBe("Done");
});

it("the list groups, sorts and moves", async () => {
  const issues = [card("APP-10", "Ten"), card("APP-2", "Two", statuses[2]), card("APP-1", "One")];
  const { wrapper, sent } = await openApp({ init, load: { ...threeColumns, issues }, move: statuses[3] });
  await click(wrapper, "List");
  const rows = () => wrapper.findAll("tbody tr").map((r) => (r.classes("group") ? r.find("button").text() : r.find("td.key").text()));
  expect(rows()).toEqual(["To Do2", "APP-10", "APP-1", "In Progress1", "APP-2", "Done0"]);

  await click(wrapper, "Key");
  expect(rows()).toEqual(["APP-1", "APP-2", "APP-10"]);
  await click(wrapper, "Key");
  expect(rows()).toEqual(["APP-10", "APP-2", "APP-1"]);

  await wrapper.find("#status-APP-2").setValue("2");
  await flushPromises();
  expect(sent("move")).toEqual([{ key: "APP-2", statuses: ["3"] }]);
  expect(shownStatus(wrapper.find("#status-APP-2"))).toBe("Done");
});

it("the other surface shows a move and a start at once", async () => {
  const { wrapper, sent, push } = await openApp({ init, load: threeColumns, issue: details() });
  await openCard(wrapper);

  await push({ op: "move", key: "APP-1", moved: statuses[3] });
  expect(columnOf(wrapper, "APP-1")).toBe("Done");
  expect(shownStatus(wrapper.find("#move-to"))).toBe("Done");

  await push({ op: "start", key: "APP-2", moved: statuses[2], current: "APP-2-second" });
  expect(columnOf(wrapper, "APP-2")).toBe("In Progress");
  expect(wrapper.find("#card-APP-2").text()).toContain("On this branch");
  expect(wrapper.find(".now").text()).toBe("Now on APP-2-second");

  await push({ op: "start", key: "APP-2", moved: null, current: "" });
  expect(columnOf(wrapper, "APP-2")).toBe("In Progress");
  expect(wrapper.find(".now").text()).toBe("Now on detached HEAD");
  expect(sent("load")).toHaveLength(1);
});

it("a stale reload can't undo a move for 30 seconds", async () => {
  fakeTime();
  const { wrapper, push } = await openApp({ init, load: threeColumns, move: statuses[2] });
  await drop(wrapper, "APP-1", "In Progress");
  await push({ op: "move", key: "APP-2", moved: statuses[3] });
  const shown = () => ["APP-1", "APP-2"].map((key) => columnOf(wrapper, key));

  vi.advanceTimersByTime(1_000);
  await click(wrapper, "Refresh");
  expect(shown()).toEqual(["In Progress", "Done"]);

  vi.advanceTimersByTime(30_000);
  await click(wrapper, "Refresh");
  expect(shown()).toEqual(["To Do", "To Do"]);
});

describe.each(["move", "start"])("changes during an own %s are applied after it", (op) => {
  const during = async () => {
    const held = Promise.withResolvers();
    const app = await openApp({ init, load: threeColumns, issue: details(), [op]: () => held.promise });
    await openCard(app.wrapper);
    if (op === "move") await drop(app.wrapper, "APP-1", "In Progress");
    else await click(app.wrapper, startButton);

    await app.push({ op: "move", key: "APP-1", moved: statuses[3] });
    await app.push({ op: "start", key: "APP-2", moved: statuses[3], current: "APP-2-second" });
    expect(columnOf(app.wrapper, "APP-2")).toBe("To Do");
    return {
      ...app,
      release(reply) {
        held.resolve(reply);
        return flushPromises();
      },
    };
  };
  const shown = (wrapper) => [columnOf(wrapper, "APP-1"), shownStatus(wrapper.find("#move-to")), columnOf(wrapper, "APP-2")];
  const badges = (wrapper) => wrapper.findAll(".card").filter((c) => c.find(".here").exists()).map((c) => c.find("b").text());

  it("and lose to its result", async () => {
    const { wrapper, release } = await during();
    await release(op === "move" ? statuses[2] : started);
    expect(shown(wrapper)).toEqual(["In Progress", "In Progress", "Done"]);
    expect(badges(wrapper)).toEqual([op === "move" ? "APP-2" : "APP-1"]);
  });

  it("and all count when it fails", async () => {
    const { wrapper, release } = await during();
    await release(offline);
    expect(shown(wrapper)).toEqual(["Done", "Done", "Done"]);
    expect(alert(wrapper).text()).toContain(offline.message);
    expect(badges(wrapper)).toEqual(["APP-2"]);
  });

  it("including a change of the board", async () => {
    const { wrapper, sent, push, release } = await during();
    await push({ op: "selectBoard" });
    expect(sent("init")).toHaveLength(1);
    await release(op === "move" ? statuses[2] : started);
    expect(sent("init")).toHaveLength(2);
    expect(columnOf(wrapper, "APP-1")).toBe("To Do");
  });
});

it("changes wait for the answer to the uncommitted files, not longer", async () => {
  const held = Promise.withResolvers();
  const { wrapper, push } = await openApp({ init, load: threeColumns, issue: details(), start: () => held.promise });
  await openCard(wrapper);
  await click(wrapper, startButton);
  await push({ op: "move", key: "APP-1", moved: statuses[3] });
  held.resolve({ needsCarry: 2, current: "main" });
  await flushPromises();

  expect(wrapper.find(".ask").exists()).toBe(true);
  expect(columnOf(wrapper, "APP-1")).toBe("Done");
});

it.each(["selectBoard", "disconnect"])("a board change elsewhere starts clean: %s", async (op) => {
  const replies = { init, load: threeColumns, issue: details(), boards };
  const { wrapper, sent, push } = await openApp(replies);
  await push({ op: "move", key: "APP-1", moved: statuses[3] });
  await openCard(wrapper);
  await wrapper.find("#search").setValue("First");
  await click(wrapper, "Show unassigned");

  replies.init = op === "selectBoard" ? secondBoard : signedOut;
  await push({ op });
  expect(sent("init")).toHaveLength(2);
  if (op === "disconnect") {
    expect(wrapper.find("[aria-label='Connect Jira']").exists()).toBe(true);
    replies.init = secondBoard;
    await push({ op: "connect" });
  }

  expect(wrapper.find("h1").text()).toBe("Second board");
  expect(wrapper.find("aside").exists()).toBe(false);
  expect(wrapper.find("#search").element.value).toBe("");
  expect(named(wrapper, "Clear filters")).toBeUndefined();
  expect(columnOf(wrapper, "APP-1")).toBe("To Do");
});

it("an old board's move can't reach the new board", async () => {
  const held = Promise.withResolvers();
  const replies = { init, load: threeColumns, boards, selectBoard: () => held.promise };
  const { wrapper, push } = await openApp(replies);
  await click(wrapper, "Change board");
  await wrapper.findAll("button").find((b) => b.text().startsWith("Second board")).trigger("click");
  await push({ op: "move", key: "APP-1", moved: statuses[3] });

  replies.init = secondBoard;
  held.resolve(null);
  await flushPromises();
  expect(wrapper.find("h1").text()).toBe("Second board");
  expect(columnOf(wrapper, "APP-1")).toBe("To Do");
});

it("sample moves can't reach the real board", async () => {
  const replies = { init: signedOut };
  const { wrapper } = await openApp(replies);
  fakeTime();
  const settle = async () => {
    await vi.advanceTimersByTimeAsync(1_000);
    await flushPromises();
  };
  await click(wrapper, "Try with sample data");
  await settle();
  await settle();
  await drop(wrapper, "APP-142", "In review");
  await settle();
  expect(columnOf(wrapper, "APP-142")).toBe("In review");

  Object.assign(replies, { init, load: { ...threeColumns, issues: [card("APP-142", "Real card")] } });
  await click(wrapper, "Connect a task app");
  expect(columnOf(wrapper, "APP-142")).toBe("To Do");
});

it("sample data has no task to open", async () => {
  fakeTime();
  vi.resetModules();
  const { demo } = await import("../src/demo.js");
  const ask = async (op, args) => {
    const reply = demo(op, args);
    reply.catch(() => {});
    await vi.advanceTimersByTimeAsync(1_000);
    return reply;
  };
  const opens = async (key) => (await ask("issue", { key })).start.opens;
  expect(await opens("APP-131")).toBe(null);

  const reply = await ask("start", { key: "APP-131", branch: "my-branch", agentBranch: false, carry: true });
  expect(reply.opens).toBe("agent");
  expect([await opens("APP-131"), await opens("APP-142")]).toEqual(["agent", null]);
  await expect(ask("openTask", { key: "APP-131" })).rejects.toThrow("This is sample data, so there is no task to open.");
});

it("a push reloads a failed view", async () => {
  const replies = { init: offline };
  const { wrapper, push } = await openApp(replies);
  Object.assign(replies, { init, load: threeColumns });
  await push({ op: "move", key: "APP-1", moved: statuses[3] });
  expect(columnOf(wrapper, "APP-1")).toBe("To Do");
});

it("a push doesn't close the board picker", async () => {
  const { wrapper, sent, push } = await openApp({ init, load: threeColumns, boards });
  await click(wrapper, "Change board");
  await push({ op: "move", key: "APP-1", moved: statuses[3] });
  await push({ op: "start", key: "APP-9", moved: null, current: "x" });
  expect(wrapper.text()).toContain("Choose a board");
  expect(alert(wrapper).exists()).toBe(false);
  expect(sent("init")).toHaveLength(1);
});

it("only one start or move runs", async () => {
  const start = Promise.withResolvers();
  const move = Promise.withResolvers();
  const replies = { init, load: threeColumns, issue: details(), start: () => start.promise, move: () => move.promise };
  const { wrapper, sent } = await openApp(replies);
  await openCard(wrapper);
  const status = () => wrapper.find("#move-to").element;

  named(wrapper, startButton).trigger("click");
  named(wrapper, startButton).trigger("click");
  await flushPromises();
  expect(status().disabled).toBe(true);
  await drop(wrapper, "APP-2", "Done");
  expect([sent("start").length, sent("move").length]).toEqual([1, 0]);

  start.resolve({ needsCarry: 2, current: "main" });
  await flushPromises();
  expect(status().disabled).toBe(false);
  await click(wrapper, "Cancel");

  const again = named(wrapper, startButton);
  carry(wrapper, "APP-2", "Done")();
  again.trigger("click");
  await flushPromises();
  expect([sent("start").length, sent("move").length]).toEqual([1, 1]);
  expect(status().disabled).toBe(true);
  expect(again.element.disabled).toBe(true);

  await click(wrapper, "List");
  expect(wrapper.find("#status-APP-1").element.disabled).toBe(true);
  move.resolve(statuses[3]);
  await flushPromises();
  expect(wrapper.find("#status-APP-1").element.disabled).toBe(false);

  replies.start = () => new Promise(() => {});
  await click(wrapper, startButton);
  expect(wrapper.find("#status-APP-1").element.disabled).toBe(true);
});

it("the keyboard keeps its place after a start and a move", async () => {
  const move = Promise.withResolvers();
  const { wrapper } = await openApp({ init, load: threeColumns, issue: details(), start: started, move: () => move.promise });
  await openCard(wrapper);
  await click(wrapper, startButton);
  expect(document.activeElement).toBe(wrapper.find("aside").element);

  await click(wrapper, "List");
  const status = () => wrapper.find("#status-APP-2");
  status().element.focus();
  await status().setValue("2");
  // Browsers take the focus from a disabled control, happy-dom doesn't.
  document.activeElement.blur();
  move.resolve(statuses[3]);
  await flushPromises();
  expect(document.activeElement).toBe(status().element);
});

it("an unanswered call ends after 90 seconds", async () => {
  fakeTime();
  const silent = () => new Promise(() => {});
  const replies = { init, load: threeColumns, issue: details(), start: silent };
  const { wrapper } = await openApp(replies);
  await openCard(wrapper);
  const pass = async (ms) => {
    vi.advanceTimersByTime(ms);
    await flushPromises();
  };

  await click(wrapper, startButton);
  await pass(89_000);
  expect(alert(wrapper).exists()).toBe(false);
  await pass(1_000);
  expect(alert(wrapper).text()).toContain("The plugin didn't respond in time. Check the branch, the card and the Agents list or the terminal tabs before you start again.");
  expect(named(wrapper, startButton).element.disabled).toBe(false);

  replies.load = silent;
  await click(wrapper, "Refresh");
  await pass(89_000);
  expect(alert(wrapper).exists()).toBe(false);
  await pass(1_000);
  expect(alert(wrapper).text()).toContain("The plugin didn't respond. Refresh and try again.");
});

it("the details show the whole card", async () => {
  const issue = {
    description: "Why it matters", acceptance: "- It works", assignee: "Other User", assigneeId: "u2", parent: "Epic one", labels: ["backend"],
    comments: [{ author: "Test User", at: "2026-12-31T10:00:00.000+0000", text: "Looks good to me" }],
  };
  const replies = { init, load: threeColumns, issue: details(issue) };
  const { wrapper } = await openApp(replies);
  await openCard(wrapper);
  const panel = wrapper.find("aside");
  for (const text of ["First card", "Other User", "Medium", "Epic one", "backend", "Why it matters", "It works", "Test User", "Looks good to me", "Now on main"]) {
    expect(panel.text()).toContain(text);
  }
  expect(named(wrapper, startButton)).toBeDefined();

  replies.issue = offline;
  await openCard(wrapper, "APP-2");
  expect(alert(wrapper).text()).toContain(offline.message);
  expect(wrapper.find("aside").exists()).toBe(false);
});

describe("signing in through the browser", () => {
  const browser = { ...jira, signIn: true, signInHelp: "Opens Atlassian in your browser." };
  const known = { ...noBoard, trackers: [browser, linear] };
  const unknown = { ...noBoard, trackers: [{ ...browser, connected: false }, linear] };
  const sites = [{ cloudId: "a", name: "Team A", address: "a.atlassian.net" }, { cloudId: "b", name: "Team B", address: "b.atlassian.net" }];
  const connected = { state: "connected", warning: null };
  const hint = "Finish signing in in your browser.";
  const signInButton = "Sign in with Jira";
  const tokenLink = "Use an API token instead";
  const status = (wrapper) => wrapper.find("[role=status]");
  const tile = (wrapper, name) => wrapper.findAll("[aria-label='Task app'] button").find((b) => b.text().startsWith(name));
  const inputs = (wrapper) => wrapper.findAll(".fields input").map((i) => i.attributes("id"));
  const nextPoll = async () => {
    await vi.advanceTimersByTimeAsync(2_000);
    await flushPromises();
  };
  const openWaiting = async (replies = {}) => {
    fakeTime();
    const all = { init: unknown, boards, signIn: { state: "waiting" }, signInPoll: { state: "waiting" }, signInCancel: null, ...replies };
    const app = await openApp(all);
    if (all.init === known) await click(app.wrapper, "Sign in again");
    await click(app.wrapper, signInButton);
    expect(status(app.wrapper).text()).toContain(hint);
    return { ...app, replies: all };
  };

  describe("sign-in comes first, the token form behind a link", () => {
    it.each([
      ["not connected", unknown, () => {}],
      ["sign in again", known, (wrapper) => click(wrapper, "Sign in again")],
      ["a refused login", { ...known, rejected: true, problem: "Jira refused the login." }, () => {}],
    ])("%s", async (_, start, arrive) => {
      const { wrapper, sent } = await openApp({ init: start, boards, connect: null });
      await arrive(wrapper);
      expect(named(wrapper, signInButton).classes()).toContain("primary");
      expect(wrapper.find(".fields").text()).toContain(browser.signInHelp);
      expect(inputs(wrapper)).toEqual([]);

      await click(wrapper, tokenLink);
      expect(inputs(wrapper)).toEqual(["site", "email", "token"]);
      await click(wrapper, "Sign in with Jira instead");
      expect(inputs(wrapper)).toEqual([]);

      await click(wrapper, tokenLink);
      await wrapper.find("#token").setValue("typed");
      await click(wrapper, "Connect Jira");
      expect(sent("connect")).toEqual([{ tracker: "jira", token: "typed" }]);
      expect(wrapper.text()).toContain("Second board");

      await click(wrapper, "Sign in again");
      expect(named(wrapper, signInButton)).toBeDefined();
    });

    it("another app keeps its form, and the token form isn't remembered", async () => {
      const { wrapper } = await openApp({ init: unknown });
      await click(wrapper, tokenLink);
      await pickApp(wrapper, "Linear");
      expect(inputs(wrapper)).toEqual(["token"]);
      expect(named(wrapper, "Sign in with Linear instead")).toBeUndefined();

      await pickApp(wrapper, "Jira");
      expect(named(wrapper, signInButton)).toBeDefined();
    });
  });

  it.each([[null], ["The old sign-in may still be valid."]])("signing in lists the boards, warning: %s", async (warning) => {
    const finished = Promise.withResolvers();
    const { wrapper, sent, replies } = await openWaiting({ signInFinish: () => finished.promise });
    expect(sent("signIn")).toEqual([{ tracker: "jira" }]);
    expect(named(wrapper, "Cancel")).toBeDefined();
    expect(named(wrapper, tokenLink)).toBeUndefined();

    replies.signInPoll = { state: "finish" };
    await nextPoll();
    expect(named(wrapper, "Connecting…").element.disabled).toBe(true);
    expect(named(wrapper, tokenLink).element.disabled).toBe(true);
    expect(named(wrapper, "Cancel")).toBeUndefined();

    finished.resolve({ ...connected, warning });
    await flushPromises();
    expect(wrapper.text()).toContain("Second board");
    expect(sent("boards")).toEqual([{ tracker: "jira", query: "" }]);
    expect(alert(wrapper).exists() ? alert(wrapper).text() : null).toBe(warning);
    expect(wrapper.element.contains(document.activeElement)).toBe(true);
  });

  it("cancel brings the form back at once", async () => {
    const poll = Promise.withResolvers();
    const { wrapper, sent } = await openWaiting({ signInPoll: () => poll.promise, signInCancel: () => new Promise(() => {}) });
    await nextPoll();
    await click(wrapper, "Cancel");
    expect(status(wrapper).exists()).toBe(false);
    expect(named(wrapper, signInButton).element.disabled).toBe(false);
    expect(sent("signInCancel")).toHaveLength(1);

    poll.resolve({ state: "finish" });
    await flushPromises();
    await nextPoll();
    expect(named(wrapper, signInButton)).toBeDefined();
    expect(sent("signInPoll")).toHaveLength(1);
  });

  it("the rest stays usable while waiting", async () => {
    const { wrapper, sent, replies } = await openWaiting({ connect: null, signInFinish: connected });
    expect(wrapper.findAll("button:disabled")).toHaveLength(0);
    await pickApp(wrapper, "Linear");
    expect(status(wrapper).exists()).toBe(false);
    await wrapper.find("#token").setValue("typed");
    await click(wrapper, "Connect Linear");
    expect(sent("connect")).toEqual([{ tracker: "linear", token: "typed" }]);
    expect(wrapper.text()).toContain("Second board");

    replies.signInPoll = { state: "finish" };
    await nextPoll();
    expect(tile(wrapper, "Jira").text()).toContain("Connected");
    expect(tile(wrapper, "Linear").attributes("aria-pressed")).toBe("true");
    expect(sent("boards")).toEqual([{ tracker: "linear", query: "" }]);
  });

  it("a waiting sign-in is still there after a look at another app", async () => {
    const { wrapper } = await openWaiting({ init: known });
    await pickApp(wrapper, "Linear");
    await pickApp(wrapper, "Jira");
    expect(status(wrapper).text()).toContain(hint);
    await click(wrapper, "Cancel");
    expect(named(wrapper, signInButton)).toBeDefined();
  });

  it("several sites are offered", async () => {
    const { wrapper, sent } = await openApp({
      init: unknown, boards, signIn: { state: "finish" }, signInFinish: ({ cloudId }) => (cloudId ? connected : { state: "choose", sites }),
    });
    await click(wrapper, signInButton);
    expect(wrapper.find(".fields").text()).toContain("Choose a Jira site");
    const offered = wrapper.findAll(".fields .choices button");
    expect(offered.map((b) => [b.find("span").text(), b.find("small").text()])).toEqual(sites.map((s) => [s.name, s.address]));

    await offered[1].trigger("click");
    await flushPromises();
    expect(sent("signInFinish")).toEqual([{}, { cloudId: "b" }]);
    expect(wrapper.text()).toContain("Second board");
  });

  describe("a blocked sign-in points to the token form", () => {
    const formWorks = async (wrapper, message) => {
      expect(alert(wrapper).text()).toBe(message);
      expect(named(wrapper, signInButton).element.disabled).toBe(false);
      await click(wrapper, tokenLink);
      expect(inputs(wrapper)).toEqual(["site", "email", "token"]);
    };

    it("when it can't start", async () => {
      const refused = "Jira sign-in isn't possible right now: the port for the browser's answer is taken. You can use “Use an API token instead”.";
      const { wrapper } = await openApp({ init: unknown, signIn: new Error(refused) });
      await click(wrapper, signInButton);
      await formWorks(wrapper, refused);
    });

    it("when it takes too long", async () => {
      const { wrapper, replies } = await openWaiting();
      replies.signInPoll = new Error("Sign-in timed out.");
      await nextPoll();
      await formWorks(wrapper, "Sign-in timed out.");
    });

    it("but not under another app", async () => {
      const { wrapper, replies } = await openWaiting();
      await pickApp(wrapper, "Linear");
      replies.signInPoll = new Error("Sign-in timed out.");
      await nextPoll();
      expect(alert(wrapper).exists()).toBe(false);
    });
  });

  describe("the keyboard focus follows the sign-in", () => {
    const focused = (wrapper) => wrapper.findAll("button, input").find((e) => e.element === document.activeElement);
    // Browsers take the focus from a disabled control, happy-dom doesn't.
    const leaveDisabled = () => document.activeElement.disabled && document.activeElement.blur();

    it("through every state", async () => {
      const finished = Promise.withResolvers();
      const { wrapper, replies } = await openWaiting({ init: known, signInFinish: () => finished.promise });
      expect(focused(wrapper).text()).toBe("Cancel");
      await click(wrapper, "Cancel");
      expect(focused(wrapper).text()).toBe(signInButton);

      await click(wrapper, tokenLink);
      expect(focused(wrapper).attributes("id")).toBe("site");
      await click(wrapper, "Sign in with Jira instead");
      expect(focused(wrapper).text()).toBe(signInButton);

      await click(wrapper, signInButton);
      replies.signInPoll = { state: "finish" };
      await nextPoll();
      leaveDisabled();
      finished.resolve({ state: "choose", sites });
      await flushPromises();
      expect(focused(wrapper).text()).toContain("Team A");

      replies.signInFinish = new Error("Jira refused.");
      await focused(wrapper).trigger("click");
      await flushPromises();
      expect(focused(wrapper).text()).toBe(signInButton);
    });

    it("from Sign in again to the sign-in button", async () => {
      const { wrapper } = await openApp({ init: known, boards });
      await click(wrapper, "Sign in again");
      expect(focused(wrapper).text()).toBe(signInButton);
    });

    it("but is never taken from another control", async () => {
      const { wrapper, replies } = await openWaiting();
      const elsewhere = tile(wrapper, "Jira").element;
      elsewhere.focus();
      replies.signInPoll = { state: "choose", sites };
      await nextPoll();
      expect(wrapper.text()).toContain("Choose a Jira site");
      expect(document.activeElement).toBe(elsewhere);
    });
  });

  it("a sign-in on the other surface closes the token form", async () => {
    const replies = { init: unknown, boards, disconnect: null };
    const { wrapper, push } = await openApp(replies);
    await click(wrapper, tokenLink);
    await wrapper.find("#token").setValue("typed");
    replies.init = known;
    await push({ op: "connect" });
    expect(wrapper.text()).toContain("Second board");

    await click(wrapper, "Disconnect Jira");
    expect(named(wrapper, signInButton)).toBeDefined();
    await click(wrapper, tokenLink);
    expect(wrapper.find("#token").element.value).toBe("");
  });

  it("sample data ends a waiting sign-in", async () => {
    const { wrapper, sent } = await openWaiting();
    await click(wrapper, "Try with sample data");
    await nextPoll();
    expect(wrapper.find(".demo").exists()).toBe(true);
    expect([sent("signInCancel").length, sent("signInPoll").length]).toEqual([1, 0]);
  });
});

describe.each([
  ["connect", "Connect Jira", signedOut, "Connected"],
  ["disconnect", "Disconnect Jira", noBoard, "Set up"],
])("a %s warning is shown", (op, name, start, state) => {
  const warning = "Atlassian didn't confirm it.";

  it.each([[{ warning }, warning], [{ warning: null }, null], [null, null]])("%j", async (reply, shown) => {
    const { wrapper } = await openApp({ init: start, boards, [op]: reply });
    await click(wrapper, name);
    expect(wrapper.find("[aria-label='Task app'] button").text()).toContain(state);
    expect(alert(wrapper).exists() ? alert(wrapper).text() : null).toBe(shown);
  });
});
