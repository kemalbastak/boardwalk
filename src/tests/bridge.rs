use super::*;
use crate::changed;

#[test]
fn changed_carries_what_moved() {
    let args = json!({ "key": " APP-7 ", "statuses": ["3"], "prompt": "do it" });
    let moved = json!({ "statusId": "3", "status": "In Review", "category": "indeterminate" });
    let started = |moved: &Value| json!({ "steps": [], "moved": moved, "current": "APP-7-x" });
    for (op, data, event) in [
        (
            "move",
            moved.clone(),
            json!({ "event": "changed", "op": "move", "key": "APP-7", "moved": moved }),
        ),
        (
            "start",
            started(&moved),
            json!({ "event": "changed", "op": "start", "key": "APP-7", "moved": moved, "current": "APP-7-x" }),
        ),
        (
            "start",
            started(&Value::Null),
            json!({ "event": "changed", "op": "start", "key": "APP-7", "moved": null, "current": "APP-7-x" }),
        ),
        (
            "connect",
            Value::Null,
            json!({ "event": "changed", "op": "connect" }),
        ),
        (
            "disconnect",
            Value::Null,
            json!({ "event": "changed", "op": "disconnect" }),
        ),
        (
            "selectBoard",
            Value::Null,
            json!({ "event": "changed", "op": "selectBoard" }),
        ),
    ] {
        assert_eq!(changed(op, &args, &data), Some(event), "{op} {data}");
    }
    let asked = json!({ "needsCarry": 2, "current": "main" });
    assert_eq!(changed("start", &args, &asked), None);
    for op in ["init", "load", "issue", "boards", "open", "nope"] {
        assert_eq!(changed(op, &args, &json!({})), None, "{op}");
    }
}

#[test]
fn changed_says_what_a_start_opens() {
    let args = json!({ "key": "APP-7" });
    let event = json!({ "event": "changed", "op": "start", "key": "APP-7", "moved": null, "current": "APP-7-x" });
    let mut data = json!({ "steps": [], "moved": null, "current": "APP-7-x", "opens": null });
    assert_eq!(changed("start", &args, &data), Some(event.clone()));
    data["opens"] = "agent".into();
    let mut opens = event;
    opens["opens"] = "agent".into();
    assert_eq!(changed("start", &args, &data), Some(opens));
}

/// Git that remembers which branch it is on.
fn branches(h: &MockHost) {
    let current = RefCell::new("main".to_owned());
    h.on_process("git", move |args, _| {
        let line = args.join(" ");
        if let Some(rest) = line.strip_prefix("switch --no-track -c ") {
            *current.borrow_mut() = rest.split(' ').next().unwrap().into();
        }
        let (status, stdout) = match line.as_str() {
            "branch --show-current" => (0, format!("{}\n", current.borrow())),
            "symbolic-ref --quiet --short refs/remotes/origin/HEAD" => (0, "origin/main\n".into()),
            l if l.starts_with("rev-parse") => (1, String::new()),
            _ => (0, String::new()),
        };
        Ok(ProcessOutput {
            status: Some(status),
            stdout,
            stderr: String::new(),
        })
    });
}

/// What the tab and the panel receive while `act` runs.
fn received(h: &MockHost, act: impl Fn()) -> (Vec<Value>, Vec<Value>) {
    let (tab, panel) = (h.tab_messages().len(), h.view_messages().len());
    act();
    let parse = |text: &String| serde_json::from_str(text).unwrap();
    (
        h.tab_messages()[tab..]
            .iter()
            .map(|m| parse(&m.2))
            .collect(),
        h.view_messages()[panel..]
            .iter()
            .map(|m| parse(&m.1))
            .collect(),
    )
}

#[test]
fn each_surface_hears_about_the_other() {
    let (h, _) = setup("new", "");
    branches(&h);
    let (tab, panel) = received(&h, || {
        call(&h, "move", json!({ "key": "APP-7", "statuses": ["3"] }));
    });
    let moved = json!({ "statusId": "3", "status": "In Review", "category": "indeterminate" });
    assert_eq!(tab, [json!({ "id": 1, "data": moved })]);
    assert_eq!(
        panel,
        [json!({ "event": "changed", "op": "move", "key": "APP-7", "moved": moved })]
    );

    let (tab, panel) = received(&h, || {
        let args = json!({ "key": "APP-7", "prompt": "do it", "branch": "APP-7-x" });
        let text = json!({ "id": 7, "op": "start", "args": args }).to_string();
        Main::default()
            .handle("panel", ViewEvent::Message(text), &h.invocation())
            .unwrap();
    });
    let moved = json!({ "statusId": "2", "status": "In Progress", "category": "indeterminate" });
    assert_eq!(
        tab,
        [
            json!({ "event": "changed", "op": "start", "key": "APP-7", "moved": moved, "current": "APP-7-x", "opens": "agent" })
        ]
    );
    assert_eq!((panel.len(), &panel[0]["id"]), (1, &json!(7)));

    let (tab, panel) = received(&h, || {
        call(&h, "move", json!({ "key": "APP-7", "statuses": ["99"] }));
    });
    assert!(tab[0]["error"].is_string(), "{tab:?}");
    assert_eq!((tab.len(), panel.len()), (1, 0));
}

fn both_apps() -> MockHost {
    let h = MockHost::install().with_capabilities(&[
        "project.read",
        "storage",
        "secrets",
        "net:*.atlassian.net",
        "net:api.linear.app",
    ]);
    h.set_project_root(Some("/a"));
    h.declare_secret("jira-auth");
    h.declare_secret("linear-auth");
    h
}

/// Connects both apps, with a Jira board in `/a` and a Linear team in `/b`.
fn two_projects() -> MockHost {
    let h = both_apps();
    h.on_fetch(|r| {
        if r.url == "https://api.linear.app/graphql" {
            ok(json!({ "data": { "viewer": { "id": "u2", "displayName": "Bo" } } }))
        } else {
            ok(json!({ "accountId": "u1", "displayName": "Ada" }))
        }
    });
    for (root, login, board) in [
        (
            "/a",
            json!({ "tracker": "jira", "site": "acme.atlassian.net", "email": "me@x.co", "token": "tok" }),
            json!({ "tracker": "jira", "id": "5", "name": "Team" }),
        ),
        (
            "/b",
            json!({ "tracker": "linear", "token": "lin_api_1" }),
            json!({ "tracker": "linear", "id": "t1", "name": "Engineering" }),
        ),
    ] {
        h.set_project_root(Some(root));
        assert!(call(&h, "connect", login)["error"].is_null());
        assert!(call(&h, "selectBoard", board)["error"].is_null());
    }
    h
}

fn refuse(status: u16) -> Result<HttpResponse, openidea_plugin::Error> {
    Ok(HttpResponse {
        status,
        headers: vec![],
        body: vec![],
    })
}

#[test]
fn a_refused_login_is_marked() {
    type Answer = fn(&HttpRequest) -> Result<HttpResponse, openidea_plugin::Error>;
    let h = two_projects();
    for (root, answer, rejected, problem) in [
        (
            "/a",
            (|_| refuse(401)) as Answer,
            true,
            json!("Jira rejected the sign-in. Check your credentials."),
        ),
        (
            "/a",
            |_| refuse(500),
            false,
            json!("Jira returned error 500."),
        ),
        (
            "/a",
            |_| Err(openidea_plugin::Error::Failed("offline".into())),
            false,
            json!("Couldn't reach Jira: HTTP request using secrets failed"),
        ),
        (
            "/a",
            |_| ok(json!({ "accountId": "u1" })),
            false,
            Value::Null,
        ),
        (
            "/b",
            |_| refuse(401),
            true,
            json!("Linear rejected the sign-in. Check your credentials."),
        ),
    ] {
        h.set_project_root(Some(root));
        h.on_fetch(answer);
        let state = &call(&h, "init", json!({}))["data"];
        assert_eq!(state["rejected"], rejected, "{state}");
        assert_eq!(state["problem"], problem);
    }
}

#[test]
fn each_project_keeps_its_own_board() {
    let h = two_projects();
    for _ in 0..2 {
        for (root, board, me) in [
            (
                "/a",
                json!({ "tracker": "jira", "id": "5", "name": "Team" }),
                "Ada",
            ),
            (
                "/b",
                json!({ "tracker": "linear", "id": "t1", "name": "Engineering" }),
                "Bo",
            ),
        ] {
            h.set_project_root(Some(root));
            let state = &call(&h, "init", json!({}))["data"];
            assert_eq!(
                (&state["board"], &state["me"]["name"]),
                (&board, &json!(me))
            );
        }
    }
    h.set_project_root(Some("/c"));
    assert_eq!(call(&h, "init", json!({}))["data"]["board"], Value::Null);
}

/// Cards `from..` of a board with `total` cards, `size` at a time.
fn page(from: usize, size: usize, total: usize, card: impl Fn(usize) -> Value) -> Vec<Value> {
    (from..total.min(from + size)).map(card).collect()
}

fn jira_board_of(total: usize, r: &HttpRequest) -> Value {
    if r.url.ends_with("/configuration") {
        return json!({ "columnConfig": { "columns": [] } });
    }
    if r.url.ends_with("/sprint?state=active") {
        return json!({ "values": [{ "id": 9, "name": "Sprint 9" }] });
    }
    if r.url.contains("/search/jql?") {
        return json!({ "issues": [], "isLast": true });
    }
    let from = r
        .url
        .split_once("nextPageToken=")
        .map_or(0, |(_, from)| from.parse().unwrap());
    let issues = page(from, 100, total, |n| json!({ "key": format!("APP-{n}") }));
    let next = from + issues.len();
    json!({ "issues": issues, "isLast": next == total, "nextPageToken": next.to_string() })
}

fn linear_board_of(total: usize, r: &HttpRequest) -> Value {
    let sent: Value = serde_json::from_slice(r.body.as_ref().unwrap()).unwrap();
    if sent["query"] == linear::TEAM {
        return json!({ "data": { "team": { "activeCycle": null, "states": { "nodes": [] } } } });
    }
    assert_eq!(sent["query"], linear::CARDS);
    let from = sent["variables"]["after"]
        .as_str()
        .map_or(0, |from| from.parse().unwrap());
    let nodes = page(
        from,
        50,
        total,
        |n| json!({ "identifier": format!("ENG-{n}") }),
    );
    let next = from + nodes.len();
    let info = json!({ "hasNextPage": next < total, "endCursor": next.to_string() });
    json!({ "data": { "issues": { "pageInfo": info, "nodes": nodes } } })
}

#[test]
fn a_large_board_stops_at_1000_cards() {
    type Board = fn(usize, &HttpRequest) -> Value;
    let h = two_projects();
    for (root, board, most) in [
        ("/a", jira_board_of as Board, 17),
        ("/b", linear_board_of, 21),
    ] {
        h.set_project_root(Some(root));
        for (total, truncated) in [(1000, false), (1001, true)] {
            h.on_fetch(move |r| ok(board(total, r)));
            let before = h.requests().len();
            let loaded = &call(&h, "load", json!({}))["data"];
            assert_eq!(loaded["issues"].as_array().unwrap().len(), 1000);
            assert_eq!(loaded["truncated"], truncated, "{root} {total}");
            let sent = h.requests().len() - before;
            assert!(sent <= most, "{root} {total}: {sent} requests");
        }
    }
}

#[test]
fn details_and_prompt_show_the_same_text() {
    let (h, _) = setup("new", "");
    h.on_fetch(|r| {
        assert!(r.url.contains("/rest/api/3/issue/APP-7"), "{}", r.url);
        let mut card = issue("new");
        card["fields"]["description"] = json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [
                { "type": "text", "text": "Due " },
                { "type": "date", "attrs": { "timestamp": "1798675200000" } },
            ] },
            { "type": "blockCard", "attrs": { "url": "https://example.com/spec" } },
            { "type": "extension", "attrs": { "extensionKey": "toc" } },
            { "type": "decisionList", "content": [
                { "type": "decisionItem", "attrs": { "state": "DECIDED" }, "content": [{ "type": "text", "text": "Use UTC" }] },
            ] },
        ] });
        ok(card)
    });
    let shown = &call(&h, "issue", json!({ "key": "APP-7" }))["data"];
    let description = shown["issue"]["description"].as_str().unwrap();
    for part in [
        "Due 2026-12-31",
        "https://example.com/spec",
        "[Content in Jira: extension]",
        "Use UTC",
    ] {
        assert!(description.contains(part), "{part}: {description}");
    }
    let prompt = shown["start"]["prompt"].as_str().unwrap();
    assert!(prompt.contains(description), "{prompt}");
}

#[test]
fn copies_the_link_of_a_card() {
    let link = json!({ "url": "https://acme.atlassian.net/browse/APP-7" });
    let (h, _) = setup("new", "");
    assert_eq!(
        call(&h, "copyLink", link.clone())["error"],
        "Boardwalk isn't allowed to copy. Allow clipboard under Settings > Plugins > Boardwalk > Permissions."
    );
    let mut caps = start::GRANTED.to_vec();
    caps.push("clipboard");
    let h = h.with_capabilities(&caps);
    for no_link in [json!({}), json!({ "url": "APP-7" })] {
        assert_eq!(call(&h, "copyLink", no_link)["error"], "This card has no link.");
    }
    assert_eq!(h.clipboard(), None);
    assert_eq!(call(&h, "copyLink", link), json!({ "id": 1, "data": null }));
    assert_eq!(h.clipboard().as_deref(), Some("https://acme.atlassian.net/browse/APP-7"));
}

#[test]
fn each_project_keeps_its_own_grouping() {
    let h = two_projects();
    let group = |root| {
        h.set_project_root(Some(root));
        call(&h, "init", json!({}))["data"]["group"].clone()
    };
    assert_eq!(group("/a"), Value::Null);
    assert_eq!(call(&h, "groupBy", json!({ "by": "parent" })), json!({ "id": 1, "data": null }));
    assert_eq!(call(&h, "groupBy", json!({ "by": "label" }))["error"], "Boardwalk can't group by that.");
    assert_eq!((group("/b"), group("/a")), (Value::Null, json!("parent")));
}

#[test]
fn jira_cards_know_their_parent_and_subtasks() {
    let (h, _) = setup("new", "");
    h.on_fetch(|_| {
        let mut card = issue("new");
        card["fields"]["parent"] = json!({ "key": "APP-1", "fields": { "summary": "Accounts" } });
        let status = json!({ "id": "4", "name": "Done", "statusCategory": { "key": "done" } });
        card["fields"]["subtasks"] = json!([
            { "key": "APP-8", "fields": { "summary": "Write the mail", "status": status, "issuetype": { "name": "Sub-task" } } },
            { "fields": { "summary": "No key" } },
        ]);
        ok(card)
    });
    let shown = &call(&h, "issue", json!({ "key": "APP-7" }))["data"]["issue"];
    assert_eq!((&shown["parent"], &shown["parentKey"]), (&json!("Accounts"), &json!("APP-1")));
    let subtasks = shown["subtasks"].as_array().unwrap();
    assert_eq!(subtasks.len(), 1);
    for (field, value) in [("key", "APP-8"), ("summary", "Write the mail"), ("type", "Sub-task"), ("status", "Done"), ("category", "done")] {
        assert_eq!(subtasks[0][field], value);
    }
}

#[test]
fn only_known_calls_are_answered() {
    let h = both_apps();
    assert_eq!(call(&h, "nope", json!({}))["error"], "not found: nope");
    let (tab, panel) = received(&h, || {
        Main::default()
            .handle(
                "panel",
                ViewEvent::Message("not json".into()),
                &h.invocation(),
            )
            .unwrap();
        let data = json!({ "key": "main", "text": "not json" }).to_string();
        let kind = "tab-message".into();
        Main::default()
            .handle("board", ViewEvent::Other { kind, data }, &h.invocation())
            .unwrap();
    });
    assert_eq!((tab.len(), panel.len()), (0, 0));
}
