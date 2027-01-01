// @vitest-environment node
import { describe, expect, it } from "vitest";
import { overlay, remaining, remember } from "../src/sync.js";

const todo = { statusId: "1", status: "To Do", category: "new" };
const doing = { statusId: "2", status: "In Progress", category: "indeterminate" };
const done = { statusId: "3", status: "Done", category: "done" };
const card = (key, status = todo) => ({ key, summary: `Card ${key}`, ...status });

describe("held moves", () => {
  it("keeps an own or remote move for 30 seconds", () => {
    const held = new Map();
    remember(held, "BW-1", doing, 0);

    expect(overlay([card("BW-1")], held, 29_999)).toEqual([card("BW-1", doing)]);
    expect(overlay([card("BW-1")], held, 30_000)).toEqual([card("BW-1", todo)]);
  });

  it("later moves of the same card win", () => {
    const held = new Map();
    remember(held, "BW-1", doing, 0);
    remember(held, "BW-1", done, 20_000);

    expect(overlay([card("BW-1")], held, 49_999)).toEqual([card("BW-1", done)]);
  });

  it.each([null, undefined])("ignores events without a status (%s)", (moved) => {
    const held = new Map();
    remember(held, "BW-1", doing, 0);
    remember(held, "BW-1", moved, 10);
    remember(held, "BW-2", moved, 10);

    expect([...held]).toEqual([["BW-1", { moved: doing, at: 0 }]]);
  });

  it("drops expired entries", () => {
    const held = new Map();
    remember(held, "BW-1", doing, 0);
    remember(held, "BW-2", doing, 30_000);

    expect([...held.keys()]).toEqual(["BW-2"]);
  });

  it("overlay leaves cards and input alone", () => {
    const held = new Map();
    remember(held, "BW-1", doing, 0);
    remember(held, "BW-9", doing, 0);
    const cards = [card("BW-1"), card("BW-2")];
    const [, other] = cards;

    const shown = overlay(cards, held, 1);

    expect(shown).toHaveLength(2);
    expect(shown[1]).toBe(other);
    expect(cards).toEqual([card("BW-1"), card("BW-2")]);
    expect(overlay([], held, 1)).toEqual([]);
  });
});

describe("events received during an own call", () => {
  it("own move beats an earlier event of the same card", () => {
    const queue = [
      { op: "move", key: "BW-1", moved: doing },
      { op: "move", key: "BW-2", moved: doing },
    ];

    expect(remaining(queue, { key: "BW-1", moved: done })).toEqual([
      { op: "move", key: "BW-1" },
      { op: "move", key: "BW-2", moved: doing },
    ]);
    expect(queue[0].moved).toEqual(doing);
  });

  it.each([
    ["a branch", "x", [{ op: "start", key: "BW-1", moved: doing }, { op: "start", key: "BW-2", moved: null }]],
    ["no branch", "", [{ op: "start", key: "BW-1", moved: doing }, { op: "start", key: "BW-2", moved: null }]],
    ["a move", undefined, [{ op: "start", key: "BW-1", moved: doing, current: "a" }, { op: "start", key: "BW-2", moved: null, current: "b" }]],
  ])("own start beats earlier branch news (%s)", (_, current, expected) => {
    const queue = [
      { op: "start", key: "BW-1", moved: doing, current: "a" },
      { op: "start", key: "BW-2", moved: null, current: "b" },
    ];

    expect(remaining(queue, { key: "BW-3", moved: done, current })).toStrictEqual(expected);
  });

  it("a start whose status step failed keeps the event's status", () => {
    const queue = [{ op: "start", key: "BW-1", moved: doing, current: "a" }];

    expect(remaining(queue, { key: "BW-1", moved: null, current: "x" })).toStrictEqual([{ op: "start", key: "BW-1", moved: doing }]);
  });

  it.each([
    ["the same card", { key: "BW-1", opens: "terminal" }, undefined],
    ["another card", { key: "BW-2", opens: "terminal" }, "agent"],
    ["nothing created", { key: "BW-1", opens: null }, "agent"],
    ["a failed call", null, "agent"],
  ])("an own start's task beats an earlier one: %s", (_, own, opens) => {
    const [left] = remaining([{ op: "start", key: "BW-1", moved: null, opens: "agent" }], own);

    expect(left.opens).toBe(opens);
  });

  it("a failed own call changes nothing", () => {
    const queue = [
      { op: "start", key: "BW-1", moved: doing, current: "a" },
      { op: "selectBoard" },
      { op: "move", key: "BW-1", moved: done },
    ];

    expect(remaining(queue, null)).toEqual(queue);
    expect(remaining(queue, { key: "BW-1", moved: done, current: "x" })).toContainEqual({ op: "selectBoard" });
  });
});
