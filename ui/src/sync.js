// Which card status wins when moves, events and reloads overlap.

/** Search results of a task app can lag behind a move, so a moved card keeps its new status this long. */
export const HOLD_MS = 30_000;

const expired = ({ at }, now) => now - at >= HOLD_MS;

export function remember(held, key, moved, now) {
  for (const [k, entry] of held) if (expired(entry, now)) held.delete(k);
  if (moved) held.set(key, { moved, at: now });
}

export const overlay = (cards, held, now) =>
  cards.map((card) => {
    const entry = held.get(card.key);
    return entry && !expired(entry, now) ? { ...card, ...entry.moved } : card;
  });

const without = (event, field) => {
  const { [field]: _, ...rest } = event;
  return rest;
};

/**
 * What is left of the events received during an own call (`own` is null when it failed). The plugin runs
 * calls one by one, so those events happened before the own call and its result is newer.
 */
export const remaining = (queue, own) =>
  queue.map((event) => {
    let left = event;
    if (own?.moved && event.key === own.key) left = without(left, "moved");
    if (own?.opens && event.key === own.key) left = without(left, "opens");
    if (typeof own?.current === "string") left = without(left, "current");
    return left;
  });
