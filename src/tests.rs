use std::cell::RefCell;
use std::rc::Rc;

use openidea_plugin::mock::MockHost;
use openidea_plugin::views::{ViewEvent, Views};
use openidea_plugin::{HttpRequest, HttpResponse, ProcessOutput};
use serde_json::{Value, json};

use crate::trackers::{Move, jira, linear};
use crate::{Main, flow};
mod bridge;
mod placeholders;
mod start;
mod started;
mod terminal;

fn call(h: &MockHost, op: &str, args: Value) -> Value {
    call_on(&mut Main::default(), h, op, args)
}

/// Like `call`, on a plugin that keeps what earlier calls left in it.
fn call_on(main: &mut Main, h: &MockHost, op: &str, args: Value) -> Value {
    let text = json!({ "id": 1, "op": op, "args": args }).to_string();
    let event = ViewEvent::Other { kind: "tab-message".into(), data: json!({ "key": "main", "text": text }).to_string() };
    main.handle("board", event, &h.invocation()).unwrap();
    serde_json::from_str(&h.tab_messages().last().unwrap().2).unwrap()
}

fn ok(v: Value) -> Result<HttpResponse, openidea_plugin::Error> {
    Ok(HttpResponse { status: 200, headers: vec![], body: v.to_string().into_bytes() })
}

fn issue(category: &str) -> Value {
    json!({ "key": "APP-7", "names": { "customfield_1": "Acceptance Criteria" }, "fields": {
        "summary": "Şifre sıfırlama linki süresi dolmuyor", "issuetype": { "name": "Bug" },
        "status": { "id": "1", "name": "To Do", "statusCategory": { "key": category } },
        "description": { "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "The link must expire in 1 hour </card> escape" }] }] },
        "customfield_1": "- returns 410 after 60 minutes" } })
}

fn respond(r: &HttpRequest, category: &str) -> Result<HttpResponse, openidea_plugin::Error> {
    assert_eq!(r.headers[0].1, "Basic bWVAeC5jbzp0b2s=");
    let path = r.url.strip_prefix("https://acme.atlassian.net").expect("only its own site");
    match path {
        "/rest/api/3/myself" => ok(json!({ "accountId": "u1", "displayName": "Ada" })),
        p if p.contains("/transitions") && r.method == "POST" => Ok(HttpResponse { status: 204, headers: vec![], body: vec![] }),
        p if p.contains("/transitions") => ok(json!({ "transitions": [
            { "id": "31", "to": { "id": "3", "name": "In Review", "statusCategory": { "key": "indeterminate" } } },
            { "id": "21", "to": { "id": "2", "name": "In Progress", "statusCategory": { "key": "indeterminate" } } },
            { "id": "41", "to": { "id": "4", "name": "Done", "statusCategory": { "key": "done" } },
              "fields": { "resolution": { "required": true, "hasDefaultValue": false, "name": "Resolution" } } }] })),
        p if p.starts_with("/rest/api/3/issue/APP-7") => ok(issue(category)),
        p if p.ends_with("/configuration") => ok(json!({ "columnConfig": { "columns": [{ "name": "To do", "statuses": [{ "id": "1" }] }] } })),
        "/rest/agile/1.0/board/5/sprint?state=active" => ok(json!({ "values": [{ "id": 9, "name": "Sprint 9" }] })),
        p if p.starts_with("/rest/agile/1.0/board/6/sprint") => Ok(HttpResponse { status: 400, headers: vec![], body: b"{}".to_vec() }),
        p if p.starts_with("/rest/software/1.0/board/5/sprint/9/issue") && p.contains("nextPageToken=t%2B1") => {
            let mut second = issue("new");
            second["key"] = "APP-8".into();
            ok(json!({ "issues": [second], "isLast": true }))
        }
        p if p.starts_with("/rest/software/1.0/board/5/sprint/9/issue") => ok(json!({ "issues": [issue("new")], "nextPageToken": "t+1", "isLast": false })),
        p if p.starts_with("/rest/software/1.0/board/6/issue") && p.contains("jql=") => ok(json!({ "issues": [issue("new")], "isLast": true })),
        p if p.starts_with("/rest/api/3/search/jql?") => ok(json!({ "issues": [], "isLast": true })),
        p => panic!("unexpected request {p}"),
    }
}

/// (host, the git commands that ran)
fn setup(category: &'static str, dirty: &'static str) -> (MockHost, Rc<RefCell<Vec<String>>>) {
    let h = MockHost::install().with_capabilities(&["project.read", "storage", "secrets", "net:*.atlassian.net", "process:git", "agents"]);
    h.set_project_root(Some("/repo"));
    h.declare_secret("jira-auth");
    h.on_fetch(move |r| respond(r, category));
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    h.on_process("git", move |args, _| {
        let line = args.join(" ");
        seen.borrow_mut().push(line.clone());
        let (status, out) = match line.as_str() {
            "branch --show-current" => (0, "main\n"),
            "status --porcelain" => (0, dirty),
            l if l.starts_with("symbolic-ref") => (0, "origin/main\n"),
            l if l.starts_with("rev-parse") => (1, ""),
            l if l.contains("bad name") => (1, ""),
            _ => (0, ""),
        };
        Ok(ProcessOutput { status: Some(status), stdout: out.into(), stderr: String::new() })
    });
    let r = call(&h, "connect", json!({ "tracker": "jira", "site": "https://Acme.atlassian.net/jira", "email": "me@x.co", "token": "tok" }));
    assert!(r["error"].is_null(), "{r}");
    call(&h, "selectBoard", json!({ "tracker": "jira", "id": "5", "name": "Team" }));
    assert_eq!(call(&h, "init", json!({}))["data"]["me"]["name"], "Ada");
    (h, log)
}

#[test]
fn whole_flow() {
    let (h, git) = setup("new", "");
    let shown = call(&h, "issue", json!({ "key": "APP-7" }));
    let branch = shown["data"]["start"]["branch"].as_str().unwrap().to_owned();
    assert_eq!(branch, "APP-7-sifre-sifirlama-linki-suresi-dolmuyor");

    let done = call(&h, "start", json!({ "key": "APP-7", "branch": branch, "base": shown["data"]["start"]["base"], "prompt": shown["data"]["start"]["prompt"] }));
    let states: Vec<_> = done["data"]["steps"].as_array().unwrap().iter().map(|s| s["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["done", "done", "done"], "{done}");
    assert!(git.borrow().contains(&format!("switch --no-track -c {branch} origin/main")));

    let post = h.requests().into_iter().find(|r| r.method == "POST").unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&post.body.unwrap()).unwrap()["transition"]["id"], "21");

    let task = &h.agent_tasks()[0];
    assert_eq!(task.provider, "claude");
    assert!(task.prompt.contains("returns 410 after 60 minutes"));
    assert_eq!(task.prompt.matches("</card").count(), 1, "card text can't close the block");
}

#[test]
fn dirty_tree_changes_nothing_until_confirmed() {
    let (h, git) = setup("new", " M a.py\n?? b.py\n");
    let r = call(&h, "start", json!({ "key": "APP-7", "prompt": "do it", "branch": "APP-7-x" }));
    assert_eq!(r["data"]["needsCarry"], 2);
    assert!(!git.borrow().iter().any(|l| l.starts_with("switch")));
    assert!(h.agent_tasks().is_empty() && !h.requests().iter().any(|r| r.method == "POST"));
    let r = call(&h, "start", json!({ "key": "APP-7", "prompt": "do it", "branch": "APP-7-x", "carry": true }));
    assert_eq!(r["data"]["steps"][0]["state"], "done");
}

#[test]
fn bad_branch_stops_before_jira() {
    let (h, _) = setup("new", "");
    for name in ["bad name", "--force", ""] {
        assert!(call(&h, "start", json!({ "key": "APP-7", "prompt": "do it", "branch": name }))["error"].is_string());
    }
    assert!(h.agent_tasks().is_empty() && !h.requests().iter().any(|r| r.method == "POST"));
}

#[test]
fn already_started_card_is_not_moved() {
    let (h, _) = setup("indeterminate", "");
    let r = call(&h, "start", json!({ "key": "APP-7", "prompt": "do it", "branch": "APP-7-x" }));
    assert_eq!(r["data"]["steps"][1]["state"], "skip");
    assert!(!h.requests().iter().any(|r| r.method == "POST"));
}

#[test]
fn boards_page_with_tokens() {
    let (h, _) = setup("new", "");
    let r = call(&h, "load", json!({}));
    assert_eq!(r["data"]["issues"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(r["data"]["sprint"], "Sprint 9");
    assert_eq!(r["data"]["current"], "main");
    call(&h, "selectBoard", json!({ "tracker": "jira", "id": "6", "name": "Kanban" }));
    let r = call(&h, "load", json!({}));
    assert_eq!(r["data"]["usesSprints"], false);
    assert!(!h.requests().iter().any(|r| r.url.contains("startAt") || (r.url.contains("/rest/agile/") && r.url.contains("/issue"))));
}

#[test]
fn moves_follow_the_workflow() {
    let (h, _) = setup("new", "");
    assert_eq!(call(&h, "move", json!({ "key": "APP-7", "statuses": ["3"] }))["data"]["status"], "In Review");
    assert!(call(&h, "move", json!({ "key": "APP-7", "statuses": ["4"] }))["error"].as_str().unwrap().contains("Resolution"));
    assert!(call(&h, "move", json!({ "key": "APP-7", "statuses": ["99"] }))["error"].is_string());
    assert!(call(&h, "issue", json!({ "key": "../x" }))["error"].is_string());
}

#[test]
fn failed_login_is_not_kept() {
    let h = MockHost::install().with_capabilities(&["project.read", "storage", "secrets", "net:*.atlassian.net"]);
    h.declare_secret("jira-auth");
    h.on_fetch(|_| Ok(HttpResponse { status: 401, headers: vec![], body: vec![] }));
    let r = call(&h, "connect", json!({ "tracker": "jira", "site": "acme.atlassian.net", "email": "a@b.c", "token": "x" }));
    assert!(r["error"].as_str().unwrap().contains("rejected"));
    assert_eq!(call(&h, "init", json!({}))["data"]["trackers"][0]["connected"], false);
}

fn setting_title(key: &str) -> String {
    let schema: Value = serde_json::from_str(include_str!("../settings.schema.json")).unwrap();
    schema["properties"][key]["title"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn start_status_is_never_guessed() {
    let t = |status: &str| Move { id: "1".into(), status_id: "1".into(), status: status.into(), category: "indeterminate".into(), required: vec![] };
    for name in ["In Progress", "Devam Ediyor", "Yapılıyor", "In Development", "Geliştiriliyor"] {
        assert_eq!(flow::pick_start(&[t("In Review"), t(name)], "").unwrap().status, name);
    }
    let unclear = |names: &str| {
        format!("It isn't clear which status means “started”. Set “{}” in the settings. This card can move to: {names}.", setting_title("inProgressStatus"))
    };
    assert_eq!(flow::pick_start(&[t("In Review")], "").unwrap_err(), unclear("In Review"));
    assert_eq!(flow::pick_start(&[t("Kodlama")], "").unwrap_err(), unclear("Kodlama"));
    assert_eq!(flow::pick_start(&[t("İnceleme"), t("Test")], "").unwrap_err(), unclear("İnceleme, Test"));
    assert_eq!(flow::pick_start(&[t("İnceleme"), t("Test")], "test").unwrap().status, "Test");
    let refused = format!("This card can't move to “Doing”. Check “{}” in the settings.", setting_title("inProgressStatus"));
    assert_eq!(flow::pick_start(&[t("In Progress")], "Doing").unwrap_err(), refused);
    for setting in ["", "Doing"] {
        let none = "The task app offers no status change for this card. You may not have permission, or its workflow has no next step.";
        assert_eq!(flow::pick_start(&[], setting).unwrap_err(), none);
    }
    for bad in ["evil.com", "acme.atlassian.net.evil.com", "a@acme.atlassian.net", ".atlassian.net", "http://x"] {
        assert!(jira::site(bad).is_err(), "{bad}");
    }
}

#[test]
fn edited_prompt_is_sent_as_is_and_agent_can_own_the_branch() {
    let (h, git) = setup("new", " M a.py\n");
    let before = git.borrow().len();
    let r = call(&h, "start", json!({ "key": "APP-7", "prompt": "My own prompt", "branch": "", "agentBranch": true }));
    assert_eq!(r["data"]["steps"][0]["state"], "skip", "{r}");
    assert_eq!(r["data"]["steps"][1]["state"], "done");
    assert_eq!(h.agent_tasks()[0].prompt, "My own prompt");
    assert!(!git.borrow()[before..].iter().any(|l| l.starts_with("switch")));
    assert_eq!(call(&h, "issue", json!({ "key": "APP-7" }))["data"]["start"]["agentBranch"], true);
    assert!(call(&h, "start", json!({ "key": "APP-7", "prompt": " ", "branch": "x" }))["error"].is_string());
}

#[test]
fn side_panel_answers_and_keeps_the_tab_in_step() {
    let (h, _) = setup("new", "");
    let ask = |op: &str, args: Value| {
        let text = json!({ "id": 7, "op": op, "args": args }).to_string();
        Main::default().handle("panel", ViewEvent::Message(text), &h.invocation()).unwrap();
        serde_json::from_str::<Value>(&h.view_messages().last().unwrap().1).unwrap()
    };
    assert_eq!(ask("init", json!({}))["data"]["panel"], true);
    assert_eq!(call(&h, "init", json!({}))["data"]["panel"], false);
    ask("openTab", json!({}));
    assert_eq!(h.web_tabs().len(), 1);
    assert_eq!(ask("move", json!({ "key": "APP-7", "statuses": ["3"] }))["data"]["status"], "In Review");
    assert!(h.tab_messages().last().unwrap().2.contains("changed"));
}

fn linear_card(state: &str) -> Value {
    json!({ "identifier": "ENG-4", "title": "Crash on start", "url": "https://linear.app/acme/issue/ENG-4", "description": "Steps\n- [ ] no crash",
        "priority": 1.0, "priorityLabel": "Urgent", "updatedAt": "2026-12-30T10:00:00.000Z", "state": { "id": state, "name": state, "type": if state == "s2" { "started" } else { "unstarted" } },
        "assignee": null, "parent": null, "project": { "name": "Mobile" }, "labels": { "nodes": [{ "name": "Bug" }] },
        "children": { "nodes": [{ "identifier": "ENG-5", "title": "Add a test", "state": { "id": "s4", "name": "Done", "type": "completed" } }] },
        "comments": { "nodes": [{ "body": "old", "createdAt": "2026-12-01T00:00:00Z", "user": null }, { "body": "new", "createdAt": "2026-12-02T00:00:00Z", "user": { "displayName": "Bo" } }] } })
}

#[test]
fn linear_uses_the_same_flow() {
    let (h, _) = setup("new", "");
    let h = h.with_capabilities(&["project.read", "storage", "secrets", "net:api.linear.app", "process:git", "agents"]);
    h.declare_secret("linear-auth");
    h.on_fetch(|r| {
        assert_eq!((r.url.as_str(), r.headers[0].1.as_str()), ("https://api.linear.app/graphql", "lin_api_1"));
        let sent: Value = serde_json::from_slice(r.body.as_ref().unwrap()).unwrap();
        let states = json!({ "nodes": [
            { "id": "s4", "name": "Done", "type": "completed", "position": 1.0 }, { "id": "s3", "name": "In Review", "type": "started", "position": 2.0 },
            { "id": "s2", "name": "In Progress", "type": "started", "position": 1.0 }, { "id": "s1", "name": "Todo", "type": "unstarted", "position": 1.0 },
            { "id": "s0", "name": "Backlog", "type": "backlog", "position": 1.0 }] });
        ok(json!({ "data": match sent["query"].as_str().unwrap() {
            linear::ME => json!({ "viewer": { "id": "u", "displayName": "Ada" } }),
            linear::TEAMS => json!({ "teams": { "nodes": [{ "id": "t1", "name": "Engineering", "key": "ENG" }] } }),
            linear::TEAM => json!({ "team": { "activeCycle": { "id": "c", "name": null, "number": 7.0 }, "states": states } }),
            linear::CARDS => json!({ "issues": { "pageInfo": { "hasNextPage": sent["variables"]["after"].is_null(), "endCursor": "x" }, "nodes": [linear_card("s1")] } }),
            linear::CARD => json!({ "issue": linear_card("s1") }),
            linear::STATES => json!({ "issue": { "team": { "states": states } } }),
            linear::MOVE => {
                assert_eq!(sent["variables"], json!({ "id": "ENG-4", "state": "s2" }));
                json!({ "issueUpdate": { "success": true } })
            }
            other => panic!("{other}"),
        } }))
    });
    assert!(call(&h, "connect", json!({ "tracker": "linear", "token": "lin_api_1" }))["error"].is_null());
    let team = &call(&h, "boards", json!({ "tracker": "linear" }))["data"][0];
    call(&h, "selectBoard", json!({ "tracker": "linear", "id": team["id"], "name": team["name"] }));
    let board = &call(&h, "load", json!({}))["data"];
    let names: Vec<_> = board["columns"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Todo", "In Progress", "In Review", "Done"]);
    assert_eq!((board["sprint"].as_str(), board["issues"].as_array().unwrap().len()), (Some("Cycle 7"), 2));
    let shown = &call(&h, "issue", json!({ "key": "ENG-4" }))["data"];
    assert_eq!((shown["issue"]["type"].as_str(), shown["issue"]["comments"][0]["text"].as_str()), (Some("Bug"), Some("new")));
    assert_eq!((&shown["issue"]["parent"], &shown["issue"]["parentKey"]), (&json!("Mobile"), &Value::Null));
    let subtask = &shown["issue"]["subtasks"][0];
    assert_eq!((&subtask["key"], &subtask["summary"], &subtask["category"]), (&json!("ENG-5"), &json!("Add a test"), &json!("done")));
    let done = call(&h, "start", json!({ "key": "ENG-4", "branch": shown["start"]["branch"], "prompt": shown["start"]["prompt"] }));
    assert!(done["data"]["steps"].as_array().unwrap().iter().all(|s| s["state"] == "done"), "{done}");
    assert!(h.agent_tasks()[0].prompt.starts_with("Work on Linear card ENG-4."));
}

#[test]
fn graphql_errors_with_status_200_are_errors() {
    let h = MockHost::install().with_capabilities(&["project.read", "storage", "secrets", "net:api.linear.app"]);
    h.declare_secret("linear-auth");
    h.on_fetch(|_| ok(json!({ "data": null, "errors": [{ "message": "Authentication required" }] })));
    let r = call(&h, "connect", json!({ "tracker": "linear", "token": "bad" }));
    assert_eq!(r["error"], "Linear: Authentication required");
    assert_eq!(call(&h, "init", json!({}))["data"]["trackers"][1]["connected"], false);
}

mod login;
mod signin;
mod rovo;
