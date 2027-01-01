// Small presentational parts, as render functions.
import { h } from "vue";

const svg = (paths, props = {}) =>
  h("svg", { width: 16, height: 16, viewBox: "0 0 16 16", fill: "none", stroke: "currentColor", "stroke-width": 1.6, "stroke-linecap": "round", "stroke-linejoin": "round", "aria-hidden": "true", ...props }, paths.map((p) => (typeof p === "string" ? h("path", { d: p }) : h(p[0], p[1]))));

const glyphs = {
  branch: ["M4.5 5.5v5", "M11.5 6.5c0 3-7 1.5-7 4", ["circle", { cx: 4.5, cy: 3.7, r: 1.7 }], ["circle", { cx: 4.5, cy: 12.3, r: 1.7 }], ["circle", { cx: 11.5, cy: 4.7, r: 1.7 }]],
  search: [["circle", { cx: 7, cy: 7, r: 4.3 }], "M10.3 10.3 14 14"],
  board: [["rect", { x: 1.8, y: 2.5, width: 3.4, height: 11, rx: 1 }], ["rect", { x: 6.3, y: 2.5, width: 3.4, height: 7.5, rx: 1 }], ["rect", { x: 10.8, y: 2.5, width: 3.4, height: 9.3, rx: 1 }]],
  list: ["M6 3.8h8M6 8h8M6 12.2h8", "M2.4 3.8h.4M2.4 8h.4M2.4 12.2h.4"],
  refresh: ["M13.4 8a5.4 5.4 0 1 1-1.6-3.8", "M13.6 1.9v3h-3"],
  expand: ["M9.5 2.5h4v4M13.3 2.7 9.2 6.8M6.5 13.5h-4v-4M2.7 13.3l4.1-4.1"],
  close: ["M4 4l8 8M12 4l-8 8"],
  open: ["M9.5 2.5h4v4", "M13.2 2.8 7.5 8.5", "M11.5 9.5v3a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1h3"],
  link: ["M6.8 9.2a2.6 2.6 0 0 0 3.7 0l2-2a2.6 2.6 0 0 0-3.7-3.7l-.9.9", "M9.2 6.8a2.6 2.6 0 0 0-3.7 0l-2 2a2.6 2.6 0 0 0 3.7 3.7l.9-.9"],
  down: ["M4 6l4 4 4-4"],
  check: ["M3.5 8.5l3 3 6-7"],
  agent: ["M8 1.8l1.5 4.7L14.2 8l-4.7 1.5L8 14.2l-1.5-4.7L1.8 8l4.7-1.5z"],
};
export const Icon = ({ name }) => svg(glyphs[name]);

/** Bug, story, task and anything else a project defines. */
export const TypeIcon = ({ type }) => {
  const t = (type || "").toLowerCase();
  const kind = /bug|hata|defect/.test(t) ? "bug" : /story|feature|hik|öykü/.test(t) ? "story" : /epic/.test(t) ? "epic" : "task";
  const shape = {
    bug: ["M5.2 6.6a2.8 2.8 0 0 1 5.6 0v2.6a2.8 2.8 0 0 1-5.6 0z", "M2.6 5l2.4 1.4M13.4 5 11 6.4M2.4 9h2.6M11 9h2.6M3 13l2.4-1.8M13 13l-2.4-1.8M6.4 2.4l.8 1.2M9.6 2.4l-.8 1.2"],
    story: ["M8 2.2 13.8 8 8 13.8 2.2 8z"],
    epic: ["M3 13V3l5 3 5-3v10"],
    task: [["rect", { x: 2.5, y: 2.5, width: 11, height: 11, rx: 2.5 }], "M5.4 8.2l1.8 1.8 3.4-3.8"],
  }[kind];
  return h("span", { class: ["type", kind], title: type || "Task", role: "img", "aria-label": type || "Task" }, [svg(shape)]);
};

export const level = (p) => {
  const t = (p || "").toLowerCase();
  if (/highest|urgent|critical|blocker|en yüksek/.test(t)) return 4;
  if (/high|major|yüksek/.test(t)) return 3;
  if (/lowest|trivial|low|minor|düşük/.test(t)) return 1;
  return t ? 2 : 0;
};
export const Priority = ({ value }) => {
  const n = level(value);
  if (!n) return null;
  return h("span", { class: ["prio", `p${n}`], title: `${value} priority`, role: "img", "aria-label": `${value} priority` }, [
    h("svg", { width: 15, height: 14, viewBox: "0 0 15 14", "aria-hidden": "true" }, [1, 2, 3, 4].map((i) => h("rect", { x: (i - 1) * 4, y: 14 - i * 3.5, width: 2.8, height: i * 3.5, rx: 0.8, class: i <= n ? "on" : "off" }))),
  ]);
};

const hue = (name) => [...name].reduce((n, ch) => (n * 31 + ch.codePointAt(0)) % 997, 7) % 6;
export const Avatar = ({ name }) =>
  h("span", { class: ["avatar", name ? `a${hue(name)}` : "none"], title: name || "Unassigned", role: "img", "aria-label": name || "Unassigned" },
    name ? name.split(/\s+/).slice(0, 2).map((w) => w[0]).join("").toUpperCase() : "–");

/** The subset of Markdown the plugin produces from card text. Text only, never HTML. */
const inline = (text) =>
  text.split(/(`[^`]+`|\*\*[^*]+\*\*|~~[^~]+~~|\[[^\]]+\]\(https:[^)\s]+\))/).map((t) => {
    if (/^`.+`$/.test(t)) return h("code", t.slice(1, -1));
    if (/^\*\*.+\*\*$/.test(t)) return h("strong", t.slice(2, -2));
    if (/^~~.+~~$/.test(t)) return h("s", t.slice(2, -2));
    const link = t.match(/^\[([^\]]+)\]\((https:[^)\s]+)\)$/);
    return link ? h("a", { href: link[2], target: "_blank", rel: "noopener" }, link[1]) : t;
  });
export const Md = ({ text }) => {
  const out = [];
  const lines = (text || "").split("\n");
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (!line.trim()) continue;
    if (line.trim().startsWith("```")) {
      const code = [];
      while (++i < lines.length && !lines[i].trim().startsWith("```")) code.push(lines[i]);
      out.push(h("pre", code.join("\n")));
      continue;
    }
    const head = line.match(/^#{1,6} (.+)/);
    if (head) { out.push(h("h4", inline(head[1]))); continue; }
    const item = /^(\s*)(?:[-*]|\d+\.) (?:\[([ x])\] )?(.*)/;
    if (item.test(line)) {
      const items = [];
      for (let m; i < lines.length && (m = lines[i].match(item)); i++)
        items.push(h("li", { style: { marginInlineStart: `${m[1].length * 8}px` }, class: { ticked: m[2] === "x" } }, inline(m[3])));
      i--;
      out.push(h(/^\s*\d/.test(line) ? "ol" : "ul", items));
      continue;
    }
    out.push(h("p", inline(line)));
  }
  return h("div", { class: "md" }, out);
};

for (const [part, props] of [[Icon, ["name"]], [TypeIcon, ["type"]], [Priority, ["value"]], [Avatar, ["name"]], [Md, ["text"]]]) part.props = props;
