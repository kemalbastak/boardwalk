//! Boardwalk: the board in the web tab sends `{id, op, args}` and gets `{id, data}` or `{id, error}`.

mod flow;
mod placeholders;
mod started;
mod terminal;
#[cfg(test)]
mod tests;
mod trackers;

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use openidea_plugin::views::{View, ViewEvent, Viewport, Views, WebTab};
use openidea_plugin::{Error, Invocation, Plugin, Project, host, register_plugin};
use serde_json::{Value, json};

use started::Place;
use trackers::signin::SignIn;
use trackers::{Move, Tracker, move_card};

const TAB: &str = "board";
const TAB_KEY: &str = "main";
const PANEL: &str = "panel";
const SCHEMA: &str = include_str!("../settings.schema.json");

#[derive(Default)]
pub struct Main {
    signing: SignIn,
}

impl Plugin for Main {
    fn run_command(&mut self, id: &str, _ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        match id {
            "open-board" => open_tab().map(|()| None),
            _ => Err(Error::NotFound(id.into())),
        }
    }
}

impl Views for Main {
    fn render(&mut self, _view: &str, _viewport: Option<Viewport>, _ctx: &Invocation) -> Result<View, Error> {
        Ok(View::message("Open the board with the “Boardwalk: Open Board” command."))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        let text = match (view, event) {
            (PANEL, ViewEvent::Message(text)) => text,
            (TAB, event) => match event.tab_message() {
                Some(message) => message.text,
                None => return Ok(()),
            },
            _ => return Ok(()),
        };
        let Ok(call) = serde_json::from_str::<Value>(&text) else { return Ok(()) };
        let op = call["op"].as_str().unwrap_or("");
        let answered = if op == "signInPoll" {
            // Asked every few seconds: a task each time would only fill the task list.
            self.signing.poll()
        } else {
            // Network calls can outlast the default 5-second budget.
            let task = host::begin_task("Boardwalk", false);
            answer(op, &call["args"], ctx, &task, &mut self.signing)
        };
        let reply = match answered {
            Ok(mut data) => {
                if op == "init" {
                    data["panel"] = (view == PANEL).into();
                }
                if let Some(event) = changed(op, &call["args"], &data) {
                    // Keep the other surface in step. It may not be open, which is fine.
                    let _ = post(if view == PANEL { TAB } else { PANEL }, &event);
                }
                json!({ "id": call["id"], "data": data })
            }
            Err(e) => json!({ "id": call["id"], "error": e.to_string() }),
        };
        post(view, &reply)
    }
}

fn open_tab() -> Result<(), Error> {
    host::open_web_tab(&WebTab::new(TAB, TAB_KEY, "Boardwalk"))
}

fn post(view: &str, message: &Value) -> Result<(), Error> {
    match view {
        PANEL => host::post_view_message(PANEL, &message.to_string()),
        _ => host::post_tab_message(TAB, TAB_KEY, &message.to_string()),
    }
}

fn setting(key: &str) -> String {
    host::setting(key).and_then(|raw| serde_json::from_str::<String>(&raw).ok()).unwrap_or_default()
}

/// 256 bits nobody can guess, as 43 URL-safe characters. There is no weaker source to fall back on.
pub(crate) fn random() -> Result<String, Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("No random numbers are available: {e}."))?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

/// The agent's id in OpenIDEA; blank if “Other” is chosen and no id is typed.
fn provider(choice: &str, typed: &str) -> String {
    match choice.trim() {
        "" => "claude".into(),
        "other" => typed.trim().into(),
        id => id.into(),
    }
}

/// The name the settings show for `id`; an id they don't list is its own name.
fn agent_name(id: &str) -> String {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap_or_default();
    let listed = schema["properties"]["agentProvider"]["enumOptions"].as_array();
    listed
        .and_then(|all| all.iter().find(|o| o["value"] == id && id != "other"))
        .and_then(|o| o["label"].as_str())
        .unwrap_or(id)
        .to_owned()
}

fn options() -> flow::Options {
    let provider = provider(&setting("agentProvider"), &setting("agentId"));
    flow::Options {
        branch_format: setting("branchFormat"),
        base: setting("baseBranch"),
        status: setting("inProgressStatus"),
        agent: agent_name(&provider),
        provider,
        extra: setting("extraInstructions"),
        intro: setting("promptIntro"),
        template: setting("promptTemplate"),
        own: placeholders::read(host::setting("placeholders").as_deref()),
        terminal: setting("startIn") == "terminal",
    }
}

/// Each project has its own board.
fn board_key(ctx: &Invocation) -> String {
    let root = ctx.project().and_then(|p: Project| p.root().ok()).unwrap_or_default();
    format!("board:{root}")
}

/// How each project groups its board: "parent", "assignee" or "".
fn group_key(ctx: &Invocation) -> String {
    board_key(ctx).replacen("board:", "group:", 1)
}

/// `{ tracker, id, name }`
fn chosen(ctx: &Invocation) -> Result<Option<Value>, Error> {
    Ok(host::storage::get(&board_key(ctx))?.and_then(|b| serde_json::from_str(&b).ok()))
}

/// The task app of this project's board.
fn client(ctx: &Invocation) -> Result<Box<dyn Tracker>, Error> {
    let board = chosen(ctx)?.ok_or("Choose a board first.")?;
    trackers::find(board["tracker"].as_str().unwrap_or(""))?
        .client(board["id"].as_str().unwrap_or(""))
}

/// Where a Start of card `key` is remembered.
fn place(ctx: &Invocation, key: String) -> Result<Place, Error> {
    let root = ctx.project().ok_or("Open a project first.")?.root()?;
    let board = chosen(ctx)?.ok_or("Choose a board first.")?;
    let app = trackers::find(board["tracker"].as_str().unwrap_or(""))?
        .id
        .to_owned();
    Ok(Place { root, app, key })
}

/// What the other surface has to know after `op` succeeded with `data`; `None` if nothing changed.
fn changed(op: &str, args: &Value, data: &Value) -> Option<Value> {
    let mut event = json!({ "event": "changed", "op": op });
    let key = || Value::from(args["key"].as_str().unwrap_or("").trim());
    match op {
        "connect" | "disconnect" | "selectBoard" => {}
        // The other surface learns of a sign-in as of any other new connection.
        "signInFinish" if data["state"] == "connected" => event["op"] = "connect".into(),
        "move" => {
            event["key"] = key();
            event["moved"] = data.clone();
        }
        "start" if data["needsCarry"].is_null() => {
            event["key"] = key();
            event["moved"] = data["moved"].clone();
            event["current"] = data["current"].clone();
            if !data["opens"].is_null() {
                event["opens"] = data["opens"].clone();
            }
        }
        _ => return None,
    }
    Some(event)
}

fn warned(warning: Option<String>) -> Value {
    json!({ "warning": warning })
}

/// Why none of the moves `all` is known to lead to the wanted column.
fn no_way(app: &str, all: &[Move]) -> String {
    if all.iter().any(|t| t.status_id.is_empty()) {
        let names: Vec<&str> = all.iter().map(|t| t.status.as_str()).collect();
        return format!(
            "It isn't clear which move leads to that column, so the card stays where it is. {app} offers: {}.",
            names.join(", ")
        );
    }
    format!("The {app} workflow doesn't allow moving this card to that column.")
}

fn answer(
    op: &str,
    args: &Value,
    ctx: &Invocation,
    task: &host::Task,
    signing: &mut SignIn,
) -> Result<Value, Error> {
    let text = |k: &str| args[k].as_str().unwrap_or("").trim().to_owned();
    let key = || match text("key") {
        k if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') => Ok(k),
        _ => Err(Error::from("Invalid card key.")),
    };
    match op {
        "signIn" => return signing.start(trackers::find(&text("tracker"))?),
        "signInFinish" => return signing.finish(&text("cloudId"), task),
        "signInCancel" => {
            signing.cancel();
            return Ok(Value::Null);
        }
        // A sign-in that waits holds a listener; no other op may run behind it.
        _ => signing.pause(),
    }
    match op {
        "init" => {
            let apps: Vec<Value> = trackers::ALL.iter().map(trackers::Spec::describe).collect();
            let board = chosen(ctx)?;
            let mut state = json!({ "trackers": apps, "board": board, "me": null, "rejected": false, "group": host::storage::get(&group_key(ctx))? });
            if let Some(spec) = board.and_then(|b| trackers::find(b["tracker"].as_str()?).ok()).filter(|spec| spec.connected()) {
                match spec.client("")?.me() {
                    Ok(me) => state["me"] = me,
                    // An expired token must not hide the way to reconnect.
                    Err(e) => {
                        state["rejected"] = (e.status == 401).into();
                        state["problem"] = e.message.into();
                    }
                }
            }
            Ok(state)
        }
        "connect" => trackers::find(&text("tracker"))?.connect(&text).map(warned),
        "disconnect" => trackers::find(&text("tracker"))?.disconnect().map(warned),
        "boards" => Ok(trackers::find(&text("tracker"))?.client("")?.boards(&text("query"))?),
        "selectBoard" => {
            let (spec, id) = (trackers::find(&text("tracker"))?, text("id"));
            if id.is_empty() {
                return Err("Couldn't select the board.".into());
            }
            host::storage::set(&board_key(ctx), &json!({ "tracker": spec.id, "id": id, "name": text("name") }).to_string())?;
            Ok(Value::Null)
        }
        "groupBy" => match text("by").as_str() {
            by @ ("" | "parent" | "assignee") => host::storage::set(&group_key(ctx), by).map(|()| Value::Null),
            _ => Err("Boardwalk can't group by that.".into()),
        },
        "load" => {
            let board = chosen(ctx)?.ok_or("Choose a board first.")?;
            let mut cards = client(ctx)?.board(board["id"].as_str().unwrap_or(""))?;
            // Lets the board mark the card whose branch is checked out.
            cards["current"] = ctx.project().as_ref().and_then(flow::current_branch).into();
            Ok(cards)
        }
        "issue" => {
            let tracker = client(ctx)?;
            let key = key()?;
            let issue = tracker.issue(&key)?;
            let mut start = flow::preview(ctx.project().as_ref(), &issue, tracker.name(), &options());
            start["agentBranch"] = (host::storage::get("agentBranch")?.as_deref() == Some("true")).into();
            start["opens"] = place(ctx, key).ok().and_then(|p| started::recall(&p)).map(|s| s.kind()).into();
            Ok(json!({ "issue": issue, "start": start }))
        }
        "move" => {
            let (tracker, key) = (client(ctx)?, key()?);
            let wanted: Vec<&str> = args["statuses"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|id| !id.is_empty()).collect();
            let all = tracker.moves(&key)?;
            let to = wanted
                .iter()
                .find_map(|id| all.iter().find(|t| t.status_id == *id))
                .ok_or_else(|| no_way(tracker.name(), &all))?;
            let moved = move_card(tracker.as_ref(), &key, to)?;
            Ok(json!({ "statusId": moved.status_id, "status": moved.status, "category": moved.category }))
        }
        "start" => {
            let project = ctx.project().ok_or("Open a project first.")?;
            let tracker = client(ctx)?;
            let place = place(ctx, key()?)?;
            let issue = tracker.issue(&place.key)?;
            let agent_branch = args["agentBranch"] == true;
            // Remember the choice for the next cards.
            host::storage::set("agentBranch", if agent_branch { "true" } else { "false" })?;
            let req = flow::Request { branch: text("branch"), base: text("base"), carry: args["carry"] == true, prompt: text("prompt"), agent_branch, terminal: args["terminal"] == true };
            flow::start(&project, tracker.as_ref(), &issue, &req, &options(), task, &place)
        }
        "open" => {
            let issue = client(ctx)?.issue(&key()?)?;
            let url = issue["url"].as_str().filter(|u| u.starts_with("https://")).ok_or("This card has no link.")?;
            host::open_url(url).map(|()| Value::Null)
        }
        "copyLink" => {
            let url = text("url");
            if !url.starts_with("https://") {
                return Err("This card has no link.".into());
            }
            host::copy_to_clipboard(&url).map(|()| Value::Null).map_err(|e| match e {
                Error::Denied(_) => "Boardwalk isn't allowed to copy. Allow clipboard under Settings > Plugins > Boardwalk > Permissions.".into(),
                e => e,
            })
        }
        "openTask" => {
            let key = key()?;
            let place = place(ctx, key).map_err(|_| started::NOTHING)?;
            started::open(&place).map(|()| Value::Null)
        }
        "openTab" => open_tab().map(|()| Value::Null),
        "settings" => host::open_settings(None).map(|()| Value::Null),
        _ => Err(Error::NotFound(op.into())),
    }
}

register_plugin!(Main, views);
