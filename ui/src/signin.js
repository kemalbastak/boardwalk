import { ref } from "vue";

const PAUSE = 2_000;

/** The browser sign-in: one attempt at a time, replies to a cancelled attempt are ignored. */
export function createSignIn(call, wait) {
  const state = ref("idle"); // idle | opening | waiting | finishing | choosing
  const sites = ref([]);
  let attempt = 0;

  function stop() {
    state.value = "idle";
    sites.value = [];
  }

  /** Resolves to `{ warning }` when connected, else to null. */
  async function follow(step, op, args) {
    const own = ++attempt;
    const current = () => own === attempt;
    state.value = step;
    try {
      let reply = await call(op, args);
      while (current()) {
        if (reply.state === "waiting") {
          state.value = "waiting";
          await wait(PAUSE);
          if (current()) reply = await call("signInPoll", {});
        } else if (reply.state === "finish") {
          state.value = "finishing";
          reply = await call("signInFinish", {});
        } else if (reply.state === "choose") {
          sites.value = reply.sites;
          state.value = "choosing";
          return null;
        } else {
          stop();
          return reply.state === "connected" ? { warning: reply.warning } : null;
        }
      }
    } catch (e) {
      if (current()) {
        stop();
        throw e;
      }
    }
    return null;
  }

  return {
    state,
    sites,
    start: async (tracker) => (state.value === "idle" ? follow("opening", "signIn", { tracker }) : null),
    choose: async (cloudId) => (state.value === "choosing" ? follow("finishing", "signInFinish", { cloudId }) : null),
    cancel() {
      attempt++;
      stop();
      call("signInCancel", {}).catch(() => {}); // the form is back already, there is nothing to report
    },
  };
}
