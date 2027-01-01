use openidea_plugin::{Error, host};

use super::start::{GRANTED, posts, start, states};
use super::*;
use crate::started::Place;

const LIST: &str = "started:/repo";
const NOTHING: &str = "Nothing was started from this card yet.";
const READY: &str = "The task is ready. Review it in the Agents window and send it yourself.";

/// What the details of card `key` say a Start opened.
fn opens(h: &MockHost, key: &str) -> Value {
    let shown = call(h, "issue", json!({ "key": key }));
    shown["data"]["start"]
        .get("opens")
        .unwrap_or_else(|| panic!("{shown}"))
        .clone()
}

fn open_task(h: &MockHost, key: &str) -> Value {
    call(h, "openTask", json!({ "key": key }))
}

fn stored(h: &MockHost) -> Value {
    serde_json::from_str(&h.storage()[LIST]).unwrap()
}

fn entry(key: &str, id: &str) -> Value {
    json!({ "app": "jira", "key": key, "agent": id })
}

/// Lets the plugin run commands and records what the task window is asked to open.
fn opened(h: MockHost) -> (MockHost, Rc<RefCell<Vec<Option<String>>>>) {
    let mut caps = GRANTED.to_vec();
    caps.push("ide.commands");
    let h = h.with_capabilities(&caps);
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    h.on_command("agents.openTask", move |arg| {
        seen.borrow_mut().push(arg.map(str::to_owned));
        Ok(None)
    });
    (h, log)
}

#[test]
fn a_start_is_remembered() {
    let (h, _) = setup("new", "");
    assert_eq!(opens(&h, "APP-7"), Value::Null);

    let first = start(&h, json!({}));
    assert_eq!(first["data"]["opens"], "agent", "{first}");
    assert_eq!(first["data"]["steps"][2]["text"], READY);
    assert_eq!(opens(&h, "APP-7"), "agent");
    assert_eq!(stored(&h), json!([entry("APP-7", "mock-agent-task-0")]));

    start(&h, json!({}));
    let latest = json!([entry("APP-7", "mock-agent-task-1")]);
    assert_eq!(stored(&h), latest);

    let h = h.with_capabilities(&GRANTED[..5]);
    let failed = start(&h, json!({}));
    assert_eq!(states(&failed)[2], "fail", "{failed}");
    assert_eq!(failed["data"].get("opens"), Some(&Value::Null));
    assert_eq!((stored(&h), opens(&h, "APP-7")), (latest, json!("agent")));
}

#[test]
fn a_start_that_asks_first_is_not_remembered() {
    let (h, _) = setup("new", " M a.py\n");
    assert_eq!(
        start(&h, json!({}))["data"],
        json!({ "needsCarry": 1, "current": "main" })
    );
    assert!(!h.storage().contains_key(LIST));
}

#[test]
fn opens_exactly_that_task() {
    let (h, _) = setup("indeterminate", "");
    h.on_fetch(|r| {
        let mut card = issue("indeterminate");
        if r.url.contains("/APP-8") {
            card["key"] = "APP-8".into();
        }
        ok(card)
    });
    let (h, log) = opened(h);
    for key in ["APP-7", "APP-8"] {
        assert_eq!(start(&h, json!({ "key": key }))["data"]["opens"], "agent");
    }
    let args = json!({ "key": "APP-7", "id": "mock-agent-task-1", "action": "agents.deleteTask" });
    let reply = call(&h, "openTask", args);
    assert_eq!(reply, json!({ "id": 1, "data": null }));
    assert_eq!(*log.borrow(), [Some("mock-agent-task-0".to_owned())]);
}

#[test]
fn opening_without_the_grant_says_how() {
    let (h, _) = setup("new", "");
    start(&h, json!({}));
    assert_eq!(
        open_task(&h, "APP-7")["error"],
        "Boardwalk isn't allowed to open the task. Allow ide.commands under Settings > Plugins > Boardwalk > Permissions, or open the task in the Agents window."
    );
    assert_eq!(opens(&h, "APP-7"), "agent");
    let moved = call(&h, "move", json!({ "key": "APP-7", "statuses": ["3"] }));
    assert_eq!(moved["data"]["status"], "In Review");
    assert_eq!(start(&h, json!({}))["data"]["opens"], "agent");

    let (h, log) = opened(h);
    h.on_command("agents.openTask", |_| {
        Err(Error::Failed("no window".into()))
    });
    assert_eq!(
        open_task(&h, "APP-7")["error"],
        "Couldn't open the agent task: no window. Look for it in the Agents window."
    );
    assert_eq!(stored(&h), json!([entry("APP-7", "mock-agent-task-1")]));

    assert_eq!(open_task(&h, "APP-8")["error"], NOTHING);
    assert_eq!(open_task(&h, "../x")["error"], "Invalid card key.");
    for root in [Some("/no-board"), None] {
        h.set_project_root(root);
        assert_eq!(open_task(&h, "APP-7")["error"], NOTHING, "{root:?}");
    }
    assert!(log.borrow().is_empty());
}

#[test]
fn other_project_or_app_has_no_task() {
    let (h, _) = setup("new", "");
    start(&h, json!({}));
    let (h, log) = opened(h);

    h.set_project_root(Some("/other"));
    let board = json!({ "tracker": "jira", "id": "5", "name": "Team" });
    call(&h, "selectBoard", board.clone());
    assert_eq!(opens(&h, "APP-7"), Value::Null);
    assert_eq!(open_task(&h, "APP-7")["error"], NOTHING);

    h.set_project_root(Some("/repo"));
    let linear = json!([{ "app": "linear", "key": "APP-7", "agent": "theirs" }]);
    host::storage::set(LIST, &linear.to_string()).unwrap();
    assert_eq!(opens(&h, "APP-7"), Value::Null);
    assert_eq!(open_task(&h, "APP-7")["error"], NOTHING);

    // A board chosen while no project was open belongs to no project.
    h.set_project_root(None);
    call(&h, "selectBoard", board);
    assert_eq!(opens(&h, "APP-7"), Value::Null);
    assert!(log.borrow().is_empty());
}

#[test]
fn the_list_is_bounded() {
    let (h, _) = setup("new", "");
    let old: Vec<Value> = (0..1000)
        .map(|n| entry(&format!("OLD-{n}"), &format!("task-{n}")))
        .collect();
    host::storage::set(LIST, &json!(old).to_string()).unwrap();
    start(&h, json!({ "prompt": "My own prompt" }));
    let mut kept = vec![entry("APP-7", "mock-agent-task-0")];
    kept.extend_from_slice(&old[..999]);
    assert_eq!(stored(&h), Value::from(kept));
}

#[test]
fn unreadable_data_is_no_task() {
    let (h, _) = setup("new", "");
    for (n, raw) in [
        "{",
        "[1]",
        "{}",
        r#"[{"app":"jira"}]"#,
        r#"[{"app":"jira","key":"APP-7","agent":7}]"#,
    ]
    .iter()
    .enumerate()
    {
        host::storage::set(LIST, raw).unwrap();
        assert_eq!(opens(&h, "APP-7"), Value::Null, "{raw}");
        assert_eq!(start(&h, json!({}))["data"]["opens"], "agent", "{raw}");
        let id = format!("mock-agent-task-{n}");
        assert_eq!(stored(&h), json!([entry("APP-7", &id)]), "{raw}");
    }
}

#[test]
fn a_start_that_isnt_remembered_says_so() {
    let (h, _) = setup("indeterminate", "");
    let ctx = h.invocation();
    let tracker = crate::client(&ctx).unwrap();
    let project = ctx.project().unwrap();
    let card = json!({ "key": "APP-7", "status": "In Progress", "category": "indeterminate" });
    let req = flow::Request {
        branch: String::new(),
        base: String::new(),
        carry: false,
        prompt: "do it".into(),
        agent_branch: true,
        terminal: false,
    };
    let place = Place {
        root: "/repo".into(),
        app: "jira".into(),
        key: "APP-7".into(),
    };
    let opt = crate::options();
    let granted: Vec<_> = GRANTED.into_iter().filter(|c| *c != "storage").collect();
    let h = h.with_capabilities(&granted);
    // After the host, so it ends before the host does.
    let task = host::begin_task("Boardwalk", false);
    let done = flow::start(&project, tracker.as_ref(), &card, &req, &opt, &task, &place).unwrap();
    let why = host::storage::get(LIST).unwrap_err();
    let text = format!("{READY} Boardwalk couldn't remember it for this card: {why}.");
    assert_eq!(
        done["steps"][2],
        json!({ "name": "agent", "state": "done", "text": text })
    );
    assert_eq!(done.get("opens"), Some(&Value::Null));
    assert_eq!(h.agent_tasks().len(), 1);
}

#[test]
fn no_place_changes_nothing() {
    let (h, git) = setup("new", "");
    let before = (git.borrow().len(), h.requests().len(), h.storage());
    for (root, why) in [
        (Some("/no-board"), "Choose a board first."),
        (None, "Open a project first."),
    ] {
        h.set_project_root(root);
        let reply = start(&h, json!({ "agentBranch": true }));
        assert_eq!(reply["error"], why);
    }
    assert_eq!(
        (git.borrow().len(), h.requests().len(), h.storage()),
        before
    );
    assert_eq!((posts(&h), h.agent_tasks().len()), (0, 0));
}

#[test]
fn an_unknown_project_folder_changes_nothing() {
    let (h, _) = setup("indeterminate", "");
    let h = h.with_capabilities(&GRANTED[1..]);
    // Without the folder the board belongs to no project, yet the task app answers.
    let board = json!({ "tracker": "jira", "id": "5", "name": "Team" });
    call(&h, "selectBoard", board);
    assert_eq!(opens(&h, "APP-7"), Value::Null);
    let before = (h.requests().len(), h.storage());
    let reply = start(&h, json!({ "agentBranch": true }));
    let why = Error::Denied("project.read".into()).to_string();
    assert_eq!(reply["error"], why);
    assert_eq!((h.requests().len(), h.storage()), before);
    assert!(h.agent_tasks().is_empty());
}
