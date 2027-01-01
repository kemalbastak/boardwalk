import { reactive } from "vue";

const START = 5;
const EDGE = 48;
const STEP = 12;

// Pointer events, because OpenIDEA's window keeps the browser's drag and drop events for files (dragDropEnabled).
export function createDrag(drop) {
  const drag = reactive({ key: "", row: "", over: -1, x: 0, y: 0 });
  let moved = false;
  let stop = () => {};

  function grab(event, key) {
    stop();
    moved = false;
    if (event.button || event.pointerType === "touch") return;
    const card = event.currentTarget;
    const board = card.closest(".board");
    const row = card.closest(".cells");
    const from = { x: event.clientX, y: event.clientY };
    let scrolling;

    const aim = () => {
      const lane = document.elementFromPoint(drag.x, drag.y)?.closest("section");
      drag.over = [...row.children].indexOf(lane);
    };
    const scroll = () => {
      const box = board.getBoundingClientRect();
      const step = (at, start, end) => (at < start + EDGE ? -STEP : at > end - EDGE ? STEP : 0);
      board.scrollBy(step(drag.x, box.left, box.right), step(drag.y, box.top, box.bottom));
      aim();
    };
    const follow = (e) => {
      if (!(e.buttons & 1)) return stop();
      if (!drag.key && Math.hypot(e.clientX - from.x, e.clientY - from.y) < START) return;
      Object.assign(drag, { x: e.clientX, y: e.clientY });
      if (!drag.key) {
        moved = true;
        drag.key = key;
        drag.row = row.dataset.row;
        card.setPointerCapture(e.pointerId);
        scrolling = setInterval(scroll, 16);
      }
      aim();
    };
    const release = (e) => {
      const dragging = drag.key;
      Object.assign(drag, { x: e.clientX, y: e.clientY });
      if (dragging) aim();
      const lane = drag.over;
      stop();
      if (dragging && lane >= 0) drop(key, lane);
    };
    const escape = (e) => {
      if (e.key !== "Escape" || !drag.key) return;
      e.stopPropagation();
      stop();
    };

    const listeners = { pointermove: follow, pointerup: release, pointercancel: () => stop() };
    for (const [type, listener] of Object.entries(listeners)) window.addEventListener(type, listener);
    window.addEventListener("keydown", escape, true);
    stop = () => {
      for (const [type, listener] of Object.entries(listeners)) window.removeEventListener(type, listener);
      window.removeEventListener("keydown", escape, true);
      clearInterval(scrolling);
      Object.assign(drag, { key: "", over: -1 });
      stop = () => {};
    };
  }

  // A mouse drag ends with a click on the card; a click from the keyboard has no detail.
  const endsDrag = (click) => moved && click.detail > 0;

  return { drag, grab, endsDrag };
}
