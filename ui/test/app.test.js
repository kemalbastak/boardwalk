import { expect, it } from "vitest";
import { openApp } from "./host.js";

const init = {
  trackers: [{ id: "jira", name: "Jira", connected: true, fields: [] }],
  board: { tracker: "jira", id: "1", name: "Boardwalk" },
  me: { id: "u1", name: "Test User" },
  rejected: [],
  panel: false,
};
const load = {
  columns: [{ name: "To Do", statuses: ["1"] }],
  issues: [
    {
      key: "BW-1", summary: "Write the first test", type: "Task", priority: "Medium", statusId: "1", status: "To Do", category: "new",
      assignee: null, assigneeId: null, parent: null, labels: [], updated: "2026-12-31T10:00:00.000+0000",
    },
  ],
  sprint: "Sprint 1",
  usesSprints: true,
  truncated: false,
  current: "",
};

it("shows the board it gets from the plugin", async () => {
  const { wrapper, sent } = await openApp({ init, load });

  expect(wrapper.text()).toContain("Write the first test");
  expect(sent("init")).toHaveLength(1);
  expect(sent("load")).toHaveLength(1);
});
