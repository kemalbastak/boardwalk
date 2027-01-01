<script setup>
import { computed, nextTick, onMounted, reactive, ref, watch } from "vue";
import { call, inIde, mode, onChanged, wait } from "./api.js";
import { createDrag } from "./drag.js";
import LaneHead from "./LaneHead.vue";
import { Avatar, Icon, Md, Priority, TypeIcon, level } from "./parts.js";
import { createSignIn } from "./signin.js";
import { overlay, remaining, remember } from "./sync.js";

const view = ref("loading"); // loading | setup | failed | board
const root = ref(null);
const demo = ref(mode.demo);
const error = ref("");
const reload = ref(false); // the error is a failed load
const busy = ref(false);
const me = ref(null);
const apps = ref([]); // task apps the plugin knows
const appId = ref("");
const appOf = (id) => apps.value.find((t) => t.id === id);
const app = computed(() => appOf(appId.value));
const tracker = computed(() => appOf(board.value?.tracker)?.name || "");
const board = ref(null);
const data = reactive({ columns: [], issues: [], sprint: "", usesSprints: true, truncated: false, subtasksProblem: null, current: "" });
const loaded = ref(false); // `data` holds the cards of `board`
const signIn = ref(false); // asks a connected app for a new login
const signing = createSignIn(call, wait);
const signingId = ref(""); // the app of the last browser sign-in
const step = computed(() => (signingId.value === appId.value ? signing.state.value : "idle"));
const tokenForm = ref(false); // the fields instead of the browser sign-in
const connectForm = ref(null);
const boards = ref(null); // null until a list arrived
const boardQuery = ref("");
const form = reactive({});
const people = ref([]); // assignee ids; "" is unassigned
const store = {
  get: (k) => { try { return localStorage.getItem(k); } catch { return null; } },
  set: (k, v) => { try { localStorage.setItem(k, v); } catch { /* the IDE frame has no storage */ } },
};
const layout = ref(store.get("boardwalk-view") === "list" ? "list" : "board");
function setLayout(v) {
  layout.value = v;
  if (!docked.value) store.set("boardwalk-view", v);
}
// Docked: the side panel behind the tool window icon. In a browser the preview imitates it.
const docked = ref(false);
function dock(on) {
  docked.value = on;
  layout.value = on ? "list" : store.get("boardwalk-view") === "list" ? "list" : "board";
}
function expand() {
  if (demo.value && !inIde) dock(false);
  else act("openTab");
}
const sort = reactive({ by: "status", down: false });
function sortBy(by) {
  sort.down = sort.by === by ? !sort.down : false;
  sort.by = by;
}
const group = ref(""); // "" | parent | assignee
function groupBy(by) {
  group.value = by;
  call("groupBy", { by }).catch((e) => fail(e.message));
}
const folded = reactive({});
const foldKey = (g) => `${group.value}:${g.id ?? g.name}`;
const fold = (g) => (folded[foldKey(g)] = !folded[foldKey(g)]);
const query = ref("");
const saving = ref("");
const held = new Map(); // moves that a lagging reload must not undo
let queue = []; // changes made elsewhere during an own move or start

const open = ref(null); // { issue, start }
const openKey = ref("");
const branch = ref("");
const base = ref("");
const note = ref(""); // how the agent should create the branch
const text = ref("");
const byAgent = ref(false);
const drafts = new Map(); // edits survive closing and reopening a card; what equals the settings stays out, so a later change there shows
const carry = ref(null);
const result = ref(null);
const starting = ref(false);
const changing = computed(() => Boolean(saving.value) || starting.value); // one own move or start at a time
const panel = ref(null);

async function run(fn) {
  const from = document.activeElement;
  error.value = "";
  busy.value = true;
  try {
    await fn();
  } catch (e) {
    fail(e.message, e.reload);
  } finally {
    busy.value = false;
    refocus(from);
  }
}
function fail(message, isLoad = false) {
  error.value = message;
  reload.value = isLoad;
}
// Comes after the boards are shown; if listing them failed too, both messages count.
function warn(reply) {
  if (reply?.warning) fail([error.value, reply.warning].filter(Boolean).join(" "));
}
// A control that was removed or disabled while it had the focus leaves the keyboard nowhere.
async function refocus(from) {
  await nextTick();
  if (!from || from === document.body || document.activeElement !== document.body) return;
  // A moved card is drawn again in its new column, under the same id.
  const again = from.isConnected ? from : document.getElementById(from.id);
  (again || panel.value || root.value)?.focus();
}

function adopt(s) {
  apps.value = s.trackers;
  me.value = s.me;
  board.value = s.board;
  group.value = s.group || "";
  appId.value = s.board?.tracker || s.trackers.find((t) => t.connected)?.id || s.trackers[0].id;
  signIn.value = Boolean(s.rejected);
  if (app.value.connected && !signIn.value) closeForm();
}
const init = () =>
  run(async () => {
    const s = await call("init").catch((e) => {
      view.value = "failed";
      throw e;
    });
    if (s.panel && !docked.value) dock(true);
    adopt(s);
    if (s.problem) {
      view.value = s.rejected ? "setup" : "failed";
      throw new Error(s.problem);
    }
    if (s.board && app.value.connected) return load();
    await showBoards();
  });

// For ops that use the task app of the open board.
const ask = (op, args) =>
  call(op, args).catch((e) => {
    checkLogin();
    throw e;
  });
// An error reply is only text; `init` knows whether the stored login was refused.
async function checkLogin() {
  const s = await call("init").catch(() => null);
  if (!s?.rejected || demo.value || view.value === "setup") return;
  adopt(s);
  view.value = "setup";
  fail(s.problem);
  openForm();
}

async function load() {
  if (view.value !== "failed") view.value = "board";
  try {
    const got = await ask("load");
    Object.assign(data, got, { issues: overlay(got.issues, held, Date.now()) });
  } catch (e) {
    if (!loaded.value && view.value === "board") view.value = "failed";
    throw Object.assign(e, { reload: true });
  }
  loaded.value = true;
  if (view.value === "failed") view.value = "board";
}
function unload() {
  loaded.value = false;
  Object.assign(data, { issues: [], columns: [], sprint: "" });
  forgetMoves();
}
// Status ids and keys of one board mean nothing on another.
function forgetMoves() {
  held.clear();
  queue = [];
}
function leaveBoard() {
  close();
  unload();
  people.value = [];
  query.value = "";
}
async function showBoards() {
  view.value = "setup";
  boards.value = null;
  if (step.value !== "idle") signIn.value = true;
  if (!app.value.connected || signIn.value) return;
  const id = appId.value;
  const list = await call("boards", { tracker: id, query: boardQuery.value });
  if (appId.value === id) boards.value = list;
}
function search() {
  if (!busy.value) run(showBoards);
}
function closeForm() {
  signIn.value = tokenForm.value = false;
  for (const k in form) delete form[k];
}
function pickApp(id) {
  appId.value = id;
  boardQuery.value = "";
  closeForm();
  run(showBoards);
}
function openForm() {
  signIn.value = true;
  showTokenForm(false);
}
function showTokenForm(on) {
  tokenForm.value = on;
  focusForm();
}
const unfocused = () => [null, document.body, root.value].includes(document.activeElement);
async function focusForm() {
  await nextTick();
  const box = connectForm.value;
  if (box && (unfocused() || box.contains(document.activeElement))) box.querySelector("input, button:not(:disabled)")?.focus();
}
function cancelForm() {
  closeForm();
  run(showBoards);
}
async function connect() {
  if (busy.value) return;
  let reply;
  await run(async () => {
    const id = appId.value;
    const args = { ...form, tracker: id };
    for (const f of app.value.fields) if (f.type === "password") form[f.id] = "";
    reply = await call("connect", args);
    appOf(id).connected = true;
    if (appId.value !== id) return;
    signIn.value = tokenForm.value = false;
    await showBoards();
  });
  warn(reply);
}
function startSignIn() {
  signingId.value = appId.value;
  signInWith(signing.start(appId.value));
}
// Not through `run`: it can take minutes, and the rest of the UI stays usable.
async function signInWith(attempt) {
  const id = signingId.value;
  const picked = () => view.value === "setup" && appId.value === id;
  error.value = "";
  try {
    const reply = await attempt;
    if (!reply) return;
    appOf(id).connected = true;
    if (picked()) {
      closeForm();
      await run(showBoards);
    }
    warn(reply);
  } catch (e) {
    if (picked()) fail(e.message);
  }
}
watch(signing.state, (now) => {
  if (["waiting", "choosing", "idle"].includes(now) && signingId.value === appId.value) focusForm();
});
function endSignIn() {
  if (signing.state.value !== "idle") signing.cancel();
  tokenForm.value = false;
}
const choose = (b) =>
  run(async () => {
    await call("selectBoard", { tracker: appId.value, id: b.id, name: b.name });
    leaveBoard();
    await init();
  });
function tryDemo() {
  endSignIn();
  mode.demo = demo.value = true;
  unload();
  init();
}
function leaveDemo() {
  endSignIn();
  mode.demo = demo.value = false;
  close();
  unload();
  init();
}
async function disconnect() {
  let reply;
  await run(async () => {
    const id = appId.value;
    reply = await call("disconnect", { tracker: id });
    appOf(id).connected = false;
    unload();
    if (appId.value === id) boards.value = null;
  });
  warn(reply);
}

const visible = computed(() => {
  const q = query.value.trim().toLowerCase();
  return data.issues.filter(
    (i) => (!people.value.length || people.value.includes(i.assigneeId || "")) && (!q || `${i.key} ${i.summary} ${i.parent || ""} ${(i.labels || []).join(" ")}`.toLowerCase().includes(q)),
  );
});
const columns = computed(() => data.columns.map((c) => ({ ...c, cards: visible.value.filter((i) => c.statuses.includes(i.statusId)) })));
const team = computed(() => {
  const seen = new Map();
  for (const i of data.issues) seen.set(i.assigneeId || "", i.assignee || null);
  const rank = (id) => (id === me.value?.id ? 0 : id ? 1 : 2);
  return [...seen].map(([id, name]) => ({ id, name })).sort((a, b) => rank(a.id) - rank(b.id) || (a.name || "").localeCompare(b.name || ""));
});
const toggle = (id) => (people.value = people.value.includes(id) ? people.value.filter((p) => p !== id) : [...people.value, id]);
const kind = (c) => data.issues.find((i) => c.statuses.includes(i.statusId))?.category || "new";
const totals = computed(() => {
  const n = { done: 0, indeterminate: 0, new: 0 };
  for (const i of data.issues) n[i.category in n ? i.category : "new"]++;
  return n;
});
const compare = {
  key: (a, b) => a.key.localeCompare(b.key, "en", { numeric: true }),
  summary: (a, b) => a.summary.localeCompare(b.summary),
  priority: (a, b) => level(b.priority) - level(a.priority),
  assignee: (a, b) => (a.assignee || "\uffff").localeCompare(b.assignee || "\uffff"),
  updated: (a, b) => (b.updated || "").localeCompare(a.updated || ""),
};
const groups = computed(() => {
  if (sort.by === "status") return sort.down ? [...columns.value].reverse() : columns.value;
  const shown = columns.value.flatMap((c) => c.cards);
  const rows = shown.sort(compare[sort.by]);
  return [{ name: "", cards: sort.down ? rows.reverse() : rows }];
});
const ownerOf = {
  parent: (i) => ({ id: i.parentKey || i.parent || "", name: i.parent || i.parentKey || "No parent", key: i.parentKey }),
  assignee: (i) => ({ id: i.assigneeId || "", name: i.assignee || "Unassigned", person: i.assignee }),
};
function split(cards) {
  const all = new Map();
  for (const i of data.issues) {
    const owner = ownerOf[group.value](i);
    if (!all.has(owner.id)) all.set(owner.id, { ...owner, cards: [], done: 0, total: 0 });
    const lane = all.get(owner.id);
    lane.total++;
    if (i.category === "done") lane.done++;
  }
  for (const i of cards) all.get(ownerOf[group.value](i).id).cards.push(i);
  const order = team.value.map((p) => p.id);
  const rank = ({ id }) => (id ? (group.value === "assignee" ? order.indexOf(id) : 0) : Infinity);
  return [...all.values()].filter((lane) => lane.cards.length).sort((a, b) => (rank(a) === rank(b) ? 0 : rank(a) - rank(b)));
}
const rows = computed(() => {
  if (!group.value) return [{ id: "", columns: columns.value }];
  const lanes = split(columns.value.flatMap((c) => c.cards));
  return lanes.map((lane) => ({ ...lane, columns: data.columns.map((c) => ({ ...c, cards: lane.cards.filter((i) => c.statuses.includes(i.statusId)) })) }));
});
const listed = computed(() => (group.value ? split(groups.value.flatMap((g) => g.cards)) : groups.value));
const columnOf = (i) => data.columns.findIndex((c) => c.statuses.includes(i.statusId));
const checkedOut = (i) => Boolean(data.current) && new RegExp(`(^|[^A-Za-z0-9])${i.key}($|[^0-9])`, "i").test(data.current);
const hidden = computed(() => {
  const known = data.columns.flatMap((c) => c.statuses);
  return data.issues.filter((i) => !known.includes(i.statusId)).length;
});

const find = (key) => data.issues.find((i) => i.key === key);
// The task app may list fewer than the board shows: Jira leaves out the cards of an epic.
const subtasks = computed(() => {
  const known = open.value?.issue.subtasks || [];
  const more = data.issues.filter((i) => i.parentKey === openKey.value && !known.some((s) => s.key === i.key));
  return [...known.map((s) => find(s.key) || s), ...more];
});
const statusOf = ({ statusId, status, category }) => ({ statusId, status, category });
function patch(key, moved) {
  if (!moved) return;
  for (const card of [find(key), open.value?.issue]) if (card?.key === key) Object.assign(card, moved);
}
function apply({ key, moved, current, opens }) {
  remember(held, key, moved, Date.now());
  patch(key, moved);
  if (opens && open.value && openKey.value === key) open.value.start.opens = opens;
  if (typeof current !== "string") return;
  data.current = current;
  if (open.value) open.value.start.current = current;
}
function receive(event) {
  if (changing.value) return void queue.push(event);
  if (["connect", "disconnect", "selectBoard"].includes(event.op)) {
    if (event.op === "connect") forgetMoves();
    else leaveBoard();
    return void init();
  }
  if (view.value === "failed") return void init();
  apply(event);
}
// Handles what arrived during an own move or start; `own` is its result, null when it changed nothing.
function settle(own) {
  const events = remaining(queue, own);
  queue = [];
  events.forEach(receive);
}

const { drag, grab, endsDrag } = createDrag((key, lane) => move(key, columns.value[lane]));
async function move(key, column) {
  // A subtask or parent can be open without being on the board.
  const card = find(key) || (open.value?.issue.key === key && open.value.issue);
  if (!card || column.statuses.includes(card.statusId) || changing.value) return;
  if (!column.statuses.length) return fail(`No status is mapped to the “${column.name}” column.`);
  const before = statusOf(card);
  const from = document.activeElement;
  let own = null;
  error.value = "";
  saving.value = key;
  patch(key, { statusId: column.statuses[0] });
  try {
    own = { key, moved: await ask("move", { key, statuses: column.statuses }) };
    apply(own);
  } catch (e) {
    // A reload may have replaced the card meanwhile; its status is newer than `before`.
    const now = find(key);
    patch(key, now && now !== card ? statusOf(now) : before);
    fail(`${key}: ${e.message}`);
  } finally {
    saving.value = "";
    settle(own);
    refocus(from);
  }
}

async function show(key) {
  openKey.value = key;
  open.value = null;
  result.value = carry.value = null;
  error.value = "";
  try {
    const got = await ask("issue", { key });
    if (openKey.value !== key) return;
    open.value = got;
    const draft = drafts.get(key);
    branch.value = draft?.branch ?? got.start.branch;
    base.value = draft?.base ?? got.start.base;
    byAgent.value = draft?.byAgent ?? got.start.agentBranch;
    note.value = draft?.note ?? template.value.note;
    text.value = draft?.text[inTerminal.value] ?? template.value.text;
    await nextTick();
    panel.value?.focus();
  } catch (e) {
    if (openKey.value === key) close();
    fail(e.message);
  }
}
const inTerminal = computed(() => Boolean(open.value?.start.terminal));
const template = computed(() => ({ note: open.value?.start.branchNote.trim(), text: open.value?.start.prompt }));
const edited = computed(() => text.value !== template.value.text || (byAgent.value && note.value !== template.value.note));
const prompt = computed(() => {
  const rule = byAgent.value ? note.value.trim() : "";
  return rule ? `${rule}\n\n${text.value}` : text.value;
});
function keep() {
  const key = openKey.value;
  // A prompt built for the Agents window is reviewed there, so it must never reach a terminal, which starts at once.
  const own = (value, given) => (value === given ? undefined : value);
  const { start } = open.value;
  const texts = { ...drafts.get(key)?.text, [inTerminal.value]: own(text.value, start.prompt) };
  drafts.set(key, { branch: own(branch.value, start.branch), base: own(base.value, start.base), byAgent: byAgent.value, note: own(note.value, template.value.note), text: texts });
}
function setByAgent(on) {
  byAgent.value = on;
  carry.value = null;
  keep();
}
function reset() {
  note.value = template.value.note;
  text.value = template.value.text;
  keep();
}
function close() {
  const key = openKey.value;
  openKey.value = "";
  open.value = null;
  nextTick(() => (document.getElementById(`card-${key}`) || root.value)?.focus());
}
async function start(withChanges = false) {
  if (changing.value) return;
  const key = openKey.value;
  const from = document.activeElement;
  let own = null;
  let problem = "";
  starting.value = true;
  carry.value = null;
  error.value = "";
  try {
    const r = await ask("start", { key, branch: branch.value, base: base.value, agentBranch: byAgent.value, prompt: prompt.value, carry: withChanges, terminal: inTerminal.value });
    if (r.needsCarry) {
      if (openKey.value === key) carry.value = r;
      return;
    }
    own = { key, moved: r.moved, current: r.current, opens: r.opens };
    apply(own);
    if (openKey.value === key) result.value = r;
    problem = r.steps.filter((s) => s.state === "fail").map((s) => s.text).join(" ");
  } catch (e) {
    problem = e.message;
  } finally {
    starting.value = false;
    settle(own);
    // Last, because a changed board clears the error. Failed steps are listed in the card's own panel.
    const listed = own && openKey.value === key && view.value === "board";
    if (problem && !listed) fail(`${key}: ${problem}`);
    refocus(from);
  }
}
const act = (op) => run(() => call(op));
async function startAgain() {
  result.value = carry.value = null;
  await nextTick();
  document.getElementById("prompt")?.focus();
}
const openTask = () => run(() => call("openTask", { key: openKey.value }));
const openInApp = () => run(() => ask("open", { key: openKey.value }));
const copied = ref("");
let copiedFor;
const copyLink = () => run(async () => {
  const { key, url } = open.value.issue;
  await call("copyLink", { url });
  copied.value = key;
  clearTimeout(copiedFor);
  copiedFor = setTimeout(() => (copied.value = ""), 2000);
});

const rtf = new Intl.RelativeTimeFormat("en", { numeric: "auto", style: "short" });
const when = (at) => {
  const mins = Math.round((new Date((at || "").replace(/([+-]\d\d)(\d\d)$/, "$1:$2")) - Date.now()) / 60000);
  if (Number.isNaN(mins)) return "";
  if (mins > -60) return rtf.format(Math.min(mins, 0), "minute");
  return mins > -1440 ? rtf.format(Math.round(mins / 60), "hour") : rtf.format(Math.round(mins / 1440), "day");
};
onChanged((event) => {
  if (!demo.value) receive(event);
});
onMounted(init);
</script>

<template>
  <div class="shell">
  <div v-if="!inIde && docked" class="code" aria-hidden="true"><b>billing/webhooks.py</b><pre>@csrf_exempt
def stripe_webhook(request):
    payload = request.body
    enqueue_event.delay(payload)
    return HttpResponse(status=200)</pre></div>
  <div ref="root" class="app" tabindex="-1" :class="{ docked }" @keydown.esc="openKey && !starting && close()">
    <p v-if="demo" class="demo">
      Sample data. Not connected to a task app, Git or an agent.
      <button v-if="inIde" class="link" @click="leaveDemo">Connect a task app</button>
    </p>

    <p v-if="view === 'loading'" class="center">Loading…</p>

    <div v-else-if="view === 'failed'" class="setup">
      <span class="logo big"><i></i><i></i><i></i></span>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <p v-else class="muted">Loading…</p>
      <div class="row">
        <button type="button" class="primary" :disabled="busy" @click="init">Retry</button>
        <button v-if="apps.length" type="button" :disabled="busy" @click="run(showBoards)">Change board</button>
      </div>
    </div>

    <div v-else-if="view === 'setup'" class="setup">
      <span class="logo big"><i></i><i></i><i></i></span>
      <h1>Choose a board for this project</h1>
      <div class="apps" role="group" aria-label="Task app">
        <button v-for="t in apps" :key="t.id" type="button" :aria-pressed="t.id === appId" :disabled="t.planned" @click="pickApp(t.id)">
          <span>{{ t.name }}</span><small>{{ t.planned ? "Planned" : t.connected ? "Connected" : "Set up" }}</small>
        </button>
      </div>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <template v-if="app?.connected && !signIn">
        <div class="row" role="group" aria-label="Find a board">
          <input id="board-query" v-model="boardQuery" aria-label="Board name" placeholder="Board name" @keydown.enter="$event.isComposing || search()" />
          <button type="button" :disabled="busy" @click="search">Search</button>
        </div>
        <div class="choices">
          <button v-for="b in boards" :key="b.id" type="button" @click="choose(b)"><Icon name="board" /><span>{{ b.name }}</span><small>{{ b.project }}</small></button>
        </div>
        <p v-if="boards && !boards.length" class="muted">No boards found.</p>
        <div class="row">
          <button v-if="board" type="button" class="link" @click="init">Back to {{ board.name }}</button>
          <button type="button" class="link" @click="openForm">Sign in again</button>
          <button type="button" class="link" @click="disconnect">Disconnect {{ app.name }}</button>
        </div>
      </template>
      <div v-else-if="app?.signIn && !tokenForm" ref="connectForm" class="fields" role="group" :aria-label="`Connect ${app.name}`">
        <p v-if="step === 'waiting'" role="status">Finish signing in in your browser. If the page there shows an error, reload it. If that doesn't help, cancel and use an API token instead.</p>
        <template v-else-if="step === 'choosing'">
          <h2>Choose a {{ app.name }} site</h2>
          <div class="choices">
            <button v-for="s in signing.sites.value" :key="s.cloudId" type="button" @click="signInWith(signing.choose(s.cloudId))"><span>{{ s.name }}</span><small>{{ s.address }}</small></button>
          </div>
        </template>
        <div class="row">
          <button v-if="step === 'waiting' || step === 'choosing'" type="button" @click="signing.cancel">Cancel</button>
          <template v-else>
            <button type="button" class="primary" :disabled="step !== 'idle'" @click="startSignIn">{{ step === "idle" ? `Sign in with ${app.name}` : "Connecting…" }}</button>
            <button v-if="app.connected && step === 'idle'" type="button" @click="cancelForm">Cancel</button>
          </template>
          <button v-if="!demo" type="button" @click="tryDemo">Try with sample data</button>
        </div>
        <template v-if="step !== 'waiting' && step !== 'choosing'">
          <p class="muted">{{ app.signInHelp }}</p>
          <div class="row"><button type="button" class="link" :disabled="step !== 'idle'" @click="showTokenForm(true)">Use an API token instead</button></div>
        </template>
      </div>
      <div v-else-if="app" ref="connectForm" class="fields" role="group" :aria-label="`Connect ${app.name}`">
        <label v-for="f in app.fields" :key="f.id">{{ f.label }} <input :id="f.id" v-model="form[f.id]" :type="f.type" :placeholder="f.placeholder" autocomplete="off" @keydown.enter="$event.isComposing || connect()" /></label>
        <p class="muted">{{ app.help }} It is stored in the system keychain.</p>
        <div class="row">
          <button type="button" class="primary" :disabled="busy" @click="connect">{{ busy ? "Connecting…" : `Connect ${app.name}` }}</button>
          <button v-if="app.connected" type="button" @click="cancelForm">Cancel</button>
          <button v-if="!demo" type="button" @click="tryDemo">Try with sample data</button>
        </div>
        <div v-if="app.signIn" class="row"><button type="button" class="link" @click="showTokenForm(false)">Sign in with {{ app.name }} instead</button></div>
      </div>
    </div>

    <template v-else>
      <header>
        <div class="title">
          <span class="logo"><i></i><i></i><i></i></span>
          <h1>{{ board.name }}</h1><span class="tag">{{ tracker }}</span>
          <button class="link" @click="run(showBoards)">Change board</button>
          <button v-if="inIde && !demo" class="link" @click="act('settings')">Settings</button>
          <div v-if="data.issues.length" class="sprint">
            <span>{{ data.sprint || "Open work" }}</span>
            <span class="bar" aria-hidden="true">
              <i class="done" :style="{ flexGrow: totals.done }"></i><i class="indeterminate" :style="{ flexGrow: totals.indeterminate }"></i><i class="new" :style="{ flexGrow: totals.new }"></i>
            </span>
            <span class="muted">{{ totals.done }} of {{ data.issues.length }} done</span>
          </div>
        </div>
        <div class="tools">
          <div class="seg" role="group" aria-label="View">
            <button :aria-pressed="layout === 'board'" @click="setLayout('board')"><Icon name="board" />Board</button>
            <button :aria-pressed="layout === 'list'" @click="setLayout('list')"><Icon name="list" />List</button>
          </div>
          <select id="group-by" aria-label="Group cards" :value="group" @change="groupBy($event.target.value)">
            <option value="">No grouping</option>
            <option value="parent">By parent</option>
            <option value="assignee">By assignee</option>
          </select>
          <label class="search"><Icon name="search" /><input id="search" v-model="query" type="search" aria-label="Search cards" placeholder="Search cards" /></label>
          <div class="team" role="group" aria-label="Filter by assignee">
            <button v-for="p in team" :key="p.id" :aria-pressed="people.includes(p.id)" :aria-label="`Show ${p.name || 'unassigned'}`" @click="toggle(p.id)"><Avatar :name="p.name" /></button>
          </div>
          <button v-if="people.length || query" class="link" @click="people = []; query = ''">Clear filters</button>
          <button v-if="docked" class="square" aria-label="Open full board" title="Open full board" @click="expand"><Icon name="expand" /></button>
          <button class="square" :class="{ spin: busy }" :disabled="busy" aria-label="Refresh" title="Refresh" @click="run(load)"><Icon name="refresh" /></button>
        </div>
      </header>
      <p v-if="error" class="alert" role="alert"><span>{{ error }}</span><span class="row"><button v-if="reload" type="button" class="link" @click="run(load)">Retry</button><button type="button" class="link" @click="error = ''; refocus($event.currentTarget)">Dismiss</button></span></p>
      <p v-if="data.truncated" class="notice">This board is large, so some cards aren't shown.</p>
      <p v-if="data.subtasksProblem" class="notice">Some subtasks may be missing: {{ data.subtasksProblem }}</p>
      <p v-if="hidden" class="notice">Cards hidden because their status isn't mapped to a column: {{ hidden }}</p>

      <div v-if="drag.key" class="card ghost" aria-hidden="true" :style="{ left: `${drag.x}px`, top: `${drag.y}px` }"><span class="sum">{{ find(drag.key)?.summary }}</span><b>{{ drag.key }}</b></div>

      <main :class="{ split: openKey }">
        <p v-if="!loaded" class="center">Loading…</p>
        <p v-else-if="data.usesSprints && !data.sprint" class="center">This board has no active sprint.</p>
        <p v-else-if="!data.issues.length" class="center">There are no cards on this board.</p>

        <div v-else-if="layout === 'board'" class="board" :class="{ dragging: drag.key, grouped: group }" :style="{ '--columns': columns.length }">
          <div v-if="group" class="heads">
            <h2 v-for="c in columns" :key="c.name"><i class="dot" :class="kind(c)"></i>{{ c.name }}<span>{{ c.cards.length }}</span></h2>
          </div>
          <div v-for="row in rows" :key="row.id" class="lane">
            <LaneHead v-if="group" :lane="row" :people="group === 'assignee'" :shut="folded[foldKey(row)]" @toggle="fold(row)" @show="show" />
            <div v-if="!group || !folded[foldKey(row)]" class="cells" :data-row="row.id">
              <section
                v-for="(c, i) in row.columns" :key="c.name" :class="{ over: drag.over === i && drag.row === row.id }" :aria-label="group ? `${row.name}: ${c.name}` : c.name"
              >
                <h2 v-if="!group"><i class="dot" :class="kind(c)"></i>{{ c.name }}<span>{{ c.cards.length }}</span></h2>
                <button
                  v-for="k in c.cards" :id="`card-${k.key}`" :key="k.key" class="card"
                  :class="{ on: k.key === openKey, wait: k.key === saving || k.key === drag.key, quiet: k.category === 'done' }"
                  @click="endsDrag($event) || show(k.key)" @pointerdown="grab($event, k.key)"
                >
                  <span v-if="k.parent && group !== 'parent'" class="parent">{{ k.parent }}</span>
                  <span class="sum">{{ k.summary }}</span>
                  <span v-if="checkedOut(k)" class="here"><Icon name="branch" />On this branch</span>
                  <span class="meta"><TypeIcon :type="k.type" /><b>{{ k.key }}</b><Priority :value="k.priority" /><Avatar :name="k.assignee" /></span>
                </button>
                <p v-if="!group && !c.cards.length" class="empty">No cards</p>
              </section>
            </div>
          </div>
        </div>

        <div v-else class="list">
          <table>
            <thead>
              <tr>
                <th v-for="[id, name] in [['key', 'Key'], ['summary', 'Summary'], ['status', 'Status'], ['priority', 'Priority'], ['assignee', 'Assignee'], ['updated', 'Updated']]" :key="id" :class="id" :aria-sort="sort.by === id ? (sort.down ? 'descending' : 'ascending') : 'none'">
                  <button @click="sortBy(id)">{{ name }}<Icon v-if="sort.by === id" name="down" :class="{ up: sort.down }" /></button>
                </th>
              </tr>
            </thead>
            <tbody v-for="g in listed" :key="foldKey(g)">
              <tr v-if="g.name" class="group">
                <th colspan="6" scope="rowgroup">
                  <LaneHead v-if="group" :lane="g" :people="group === 'assignee'" :shut="folded[foldKey(g)]" @toggle="fold(g)" @show="show" />
                  <button v-else :aria-expanded="!folded[foldKey(g)]" @click="fold(g)"><Icon name="down" :class="{ shut: folded[foldKey(g)] }" /><i class="dot" :class="kind(g)"></i>{{ g.name }}<span>{{ g.cards.length }}</span></button>
                </th>
              </tr>
              <template v-if="!g.name || !folded[foldKey(g)]">
                <tr v-for="k in g.cards" :key="k.key" class="item" :class="{ on: k.key === openKey, wait: k.key === saving }" @click="show(k.key)">
                  <td class="key"><TypeIcon :type="k.type" />{{ k.key }}</td>
                  <td class="summary">
                    <button :id="`card-${k.key}`" @click.stop="show(k.key)">{{ k.summary }}</button>
                    <span v-if="checkedOut(k)" class="here"><Icon name="branch" />On this branch</span>
                    <span v-if="k.parent && group !== 'parent'" class="parent">{{ k.parent }}</span>
                  </td>
                  <td class="status" @click.stop>
                    <select :id="`status-${k.key}`" class="pill" :class="k.category" :aria-label="`Status of ${k.key}`" :disabled="changing" :value="columnOf(k)" @change="move(k.key, data.columns[+$event.target.value])">
                      <option v-for="(c, i) in data.columns" :key="c.name" :value="i">{{ c.name }}</option>
                    </select>
                  </td>
                  <td class="priority"><Priority :value="k.priority" /><span>{{ k.priority }}</span></td>
                  <td class="assignee"><Avatar :name="k.assignee" /><span>{{ k.assignee || "Unassigned" }}</span></td>
                  <td class="updated">{{ when(k.updated) }}</td>
                </tr>
              </template>
            </tbody>
          </table>
          <p v-if="!visible.length" class="center">No cards match your filters.</p>
        </div>

        <aside v-if="openKey" ref="panel" tabindex="-1" :aria-label="openKey">
          <p v-if="!open" class="center">Opening card…</p>
          <template v-else>
            <div class="top">
              <TypeIcon :type="open.issue.type" /><b>{{ openKey }}</b>
              <button v-if="!demo" class="square" :aria-label="`Open in ${tracker}`" :title="`Open in ${tracker}`" @click="openInApp"><Icon name="open" /></button>
              <button v-if="!demo" class="square" :aria-label="copied === openKey ? 'Link copied' : 'Copy link'" :title="copied === openKey ? 'Link copied' : 'Copy link'" @click="copyLink"><Icon :name="copied === openKey ? 'check' : 'link'" /></button>
              <button class="square close" aria-label="Close" @click="close"><Icon name="close" /></button>
            </div>
            <h1>{{ open.issue.summary }}</h1>
            <dl>
              <dt>Status</dt>
              <dd>
                <select id="move-to" class="pill" :class="open.issue.category" aria-label="Status" :disabled="changing" :value="columnOf(open.issue)" @change="move(openKey, data.columns[+$event.target.value])">
                  <option v-if="columnOf(open.issue) < 0" :value="-1" disabled>{{ open.issue.status }}</option>
                  <option v-for="(c, i) in data.columns" :key="c.name" :value="i">{{ c.name }}</option>
                </select>
              </dd>
              <dt>Assignee</dt><dd><Avatar :name="open.issue.assignee" />{{ open.issue.assignee || "Unassigned" }}</dd>
              <dt>Priority</dt><dd><Priority :value="open.issue.priority" />{{ open.issue.priority || "None" }}</dd>
              <template v-if="open.issue.parent"><dt>Parent</dt><dd><button v-if="open.issue.parentKey" class="link up" :title="`Open ${open.issue.parentKey}`" @click="show(open.issue.parentKey)">{{ open.issue.parent }}</button><template v-else>{{ open.issue.parent }}</template></dd></template>
              <template v-if="open.issue.labels?.length"><dt>Labels</dt><dd><span v-for="l in open.issue.labels" :key="l" class="tag">{{ l }}</span></dd></template>
            </dl>

            <div class="flow">
              <h2>Start work</h2>
              <ol v-if="result" class="steps" role="status">
                <li v-for="s in result.steps" :key="s.name" :class="s.state"><i><Icon :name="s.state === 'done' ? 'check' : s.state === 'fail' ? 'close' : 'down'" /></i><span>{{ s.text }}</span></li>
              </ol>
              <template v-if="open.start.opens">
                <button type="button" :disabled="busy || starting" @click="openTask"><Icon name="open" />{{ open.start.opens === "terminal" ? "Open terminal" : "Open agent task" }}</button>
                <p v-if="open.start.opens === 'terminal'" class="muted">Claude Code was started in a terminal from this card. The button shows it while it is still running in this window.</p>
                <p v-else class="muted">Boardwalk created an agent task from this card. It can't see whether you sent or deleted the task.</p>
              </template>
              <button v-if="result" type="button" class="link reset" @click="startAgain">Start again</button>
              <template v-else>
                <div class="seg wide" role="group" aria-label="Who creates the branch">
                  <button :aria-pressed="!byAgent" :disabled="starting" @click="byAgent && setByAgent(false)">Name it here</button>
                  <button id="by-agent" :aria-pressed="byAgent" :disabled="starting" @click="byAgent || setByAgent(true)">Use my branch rule</button>
                </div>
                <template v-if="!byAgent">
                  <label>Branch <input id="branch" v-model="branch" class="mono" spellcheck="false" :disabled="starting" @input="keep" /></label>
                  <label>Start from <input id="base" v-model="base" class="mono" spellcheck="false" :placeholder="open.start.base || 'No main branch found, enter one'" :disabled="starting" @input="keep" /></label>
                </template>
                <template v-else>
                  <p class="muted">{{ open.start.agent || "The agent" }} names and creates the branch from the rule in your CLAUDE.md.</p>
                  <label>Branch instructions
                    <textarea id="note" v-model="note" class="mono" rows="4" :disabled="starting" @input="keep"></textarea></label>
                </template>
                <p v-if="open.start.gitError" class="error">{{ open.start.gitError }}</p>
                <p v-else class="now"><Icon name="branch" /><span>Now on <span class="mono">{{ open.start.current || "detached HEAD" }}</span></span></p>
                <label>Prompt for {{ open.start.agent || "the agent" }}
                  <textarea id="prompt" v-model="text" class="mono" rows="9" :aria-describedby="open.start.unused ? 'unused' : null" :disabled="starting" @input="keep"></textarea></label>
                <button v-if="edited" class="link reset" @click="reset">Reset to template</button>
                <div v-if="open.start.unused" id="unused" role="note" class="muted">
                  <p>{{ open.start.unused.hint }}</p>
                  <ul><li v-for="(line, i) in open.start.unused.lines" :key="i">{{ line }}</li></ul>
                  <p v-if="open.start.unused.more > 0">And {{ open.start.unused.more }} more.</p>
                </div>
                <p v-if="inTerminal">{{ open.start.agent || "The agent" }} starts working in a terminal as soon as you click. There is no review step, so check the prompt first.</p>
                <div v-if="carry" class="ask" role="alert">
                  <p>Uncommitted files on <span class="mono">{{ carry.current || "detached HEAD" }}</span>: {{ carry.needsCarry }}. Move them to the new branch?</p>
                  <div class="row"><button class="primary" :disabled="changing" @click="start(true)">Move and start</button><button @click="carry = null">Cancel</button></div>
                </div>
                <button v-else class="primary go" :disabled="changing || !text.trim() || (!byAgent && (!!open.start.gitError || !branch.trim()))" @click="start()">
                  <Icon name="agent" />{{ starting ? "Starting…" : `${open.start.opens ? "Start again" : "Start"} with ${open.start.agent || "the agent"}` }}
                </button>
              </template>
            </div>

            <div v-if="subtasks.length" class="subtasks">
              <h2>Subtasks <span class="muted">{{ subtasks.filter((s) => s.category === "done").length }} of {{ subtasks.length }} done</span></h2>
              <button v-for="s in subtasks" :key="s.key" :aria-label="`${s.key} ${s.summary}, ${s.status}`" @click="show(s.key)"><TypeIcon :type="s.type" /><span class="sum">{{ s.summary }}</span><span class="pill" :class="s.category">{{ s.status }}</span></button>
            </div>

            <div class="body">
              <h2>Description</h2>
              <Md v-if="open.issue.description" :text="open.issue.description" /><p v-else class="muted">No description.</p>
              <template v-if="open.issue.acceptance"><h2>Acceptance criteria</h2><Md :text="open.issue.acceptance" /></template>
              <template v-if="open.issue.comments.length">
                <h2>Latest comments</h2>
                <div v-for="(m, i) in open.issue.comments" :key="i" class="comment">
                  <Avatar :name="m.author" /><div><b>{{ m.author }}</b> <span class="muted">{{ when(m.at) }}</span><Md :text="m.text" /></div>
                </div>
              </template>
            </div>
          </template>
        </aside>
      </main>
    </template>
  </div>
  <nav v-if="!inIde" class="stripe" aria-label="OpenIDEA tool windows">
    <button :aria-pressed="docked" aria-label="Boardwalk side panel" title="Boardwalk side panel" @click="dock(!docked)"><span class="logo"><i></i><i></i><i></i></span></button>
  </nav>
  </div>
</template>
